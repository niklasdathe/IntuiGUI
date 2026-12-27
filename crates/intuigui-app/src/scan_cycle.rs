//! The scan cycle (roadmap backlog 8, steps 8.1 and 8.5; issue #75): drive the profile
//! scanner along the part in the chuck, take the profile it writes, and say what it shows.
//!
//! The scanner rides on the Z slide, in front of the tools ([`Scanner::ahead`]). So a scan
//! is a program like any other: the tools go out in X, the spindle turns, and the carriage
//! draws the beam along the part from the jaws to the front end. It stands still where
//! IntuiCAM asks for a stop ([`intuicam_project::Job::scan_stops`]). The operator sees the
//! path first, and nothing moves before *Start the scan*. Pause and stop are the
//! controller's own, as for every program.
//!
//! The profile is IntuiSCAN's `profile-v1.json`. It comes from the scanner's program, through
//! a folder, or from [`simulate`], which says in the file that it measured nothing. No
//! scanner has been built yet.
//!
//! No standard fixes such a cycle. Axes are those of ISO 841, the program is ISO 6983 with
//! LinuxCNC's `G53`, `G7` and `G49`, as in IntuiCAM's programs.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use egui::{Align2, Color32, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, Vec2};
use intuicam_analysis::Feature;
use intuicam_cam::{OperationKind, Plan};
use intuicam_geom::lathe::Zr;
use intuicam_project::scan::{MeasuredProfile, PROFILE_FORMAT, Sample, SectionForm};
use intuicam_project::scan_stops::{self, StopOptions};
use intuicam_project::{FitRequest, Job};
use intuicam_tooling::{MachineProfile, Quality};
use intuigui_protocol::{
    Axis, MachineState, MachineStatus, ProgramState, ToolEntry, ToolValues, WORK_OFFSETS,
};
use intuigui_words::tr;
use web_time::{Duration, Instant};

use crate::correction::{Correction, corrections};
use crate::design::{self, Role, space, text};
use crate::pad::Keys;
use crate::report::{self, Report};
use crate::scan::{action, button, error_note, field, is_scan, mm, muted, number, said, sentence};
use crate::scan_turret::{self, Turn};
use crate::set_tools;
use crate::tools;

/// How far the beam runs in front of the tool plane on the Intui lathe (mm): the `BEAM_D` of
/// IntuiLATHE's `mechanics/design/concept.py`. A design value, nothing is built.
pub const INTUI_AHEAD: f64 = 109.0;

/// Speed of the carriage while it scans (mm/s) and the spacing of the samples (mm):
/// IntuiSCAN's README, "Predicted performance".
const SPEED: f64 = 1.0;
const SPACING: f64 = 0.2;

/// Frames per second and the wanted spindle speed (1/min), from the same place.
const FRAMES: f64 = 125.0;
const RPM: f64 = 600.0;

/// How far the beam starts in front of the jaws and ends in front of the part (mm). The beam
/// is 0.4 mm high on the part (IntuiSCAN `params/tls2.yaml`). Chosen.
const CLEAR: f64 = 1.0;

/// Time for the spindle to reach its speed (s). Chosen.
const SPIN_UP: f64 = 3.0;

/// How long the controller may take to start the program.
const START: Duration = Duration::from_secs(10);

/// How often the scanner's folder is looked at.
const LOOK: Duration = Duration::from_millis(500);

/// The scanner of a lathe.
#[derive(Debug, Clone)]
pub struct Scanner {
    /// How far the beam runs in front of the tool plane, towards the chuck (mm).
    pub ahead: f64,
    /// Where its profiles come from.
    pub source: Source,
}

/// Where the profiles come from.
#[derive(Debug, Clone)]
pub enum Source {
    /// The scanner's program writes each `profile-v1.json` into this folder.
    Folder(PathBuf),
    /// There is no scanner. The part is taken to be as planned; one nobody knows is
    /// `unknown`, the text of a simulated profile.
    Simulated {
        /// What it shows of an unknown part.
        unknown: String,
    },
}

impl Scanner {
    /// The stand-in for a scanner, with the place of the Intui lathe's.
    pub fn simulated() -> Scanner {
        Scanner {
            ahead: INTUI_AHEAD,
            source: Source::Simulated {
                unknown: crate::demo::SCAN.1.into(),
            },
        }
    }
}

/// What is wanted of a changed part ([`crate::scan::OpenScan::wanted`]). Its z counts from
/// the program's zero.
#[derive(Debug, Clone)]
pub struct Wanted {
    /// The outside, front to back.
    pub contour: Vec<Zr>,
    /// The surfaces that were changed, with their nominal sizes.
    pub features: Vec<Feature>,
    /// Their fits.
    pub fits: Vec<FitRequest>,
    /// Where threads are.
    pub thread_zones: Vec<[f64; 4]>,
    /// The general tolerance.
    pub quality: Quality,
    /// Face of the jaws.
    pub jaws: f64,
}

/// A part made from a drawing, as it stands in the chuck.
#[derive(Clone)]
pub struct Made {
    /// The part.
    pub job: Box<Job>,
    /// Whether it stands turned round (its second set-up).
    pub turned: bool,
    /// Face of the jaws (mm from the zero of the set-up).
    pub jaws: f64,
    /// What cut it.
    operations: std::sync::Arc<Vec<intuicam_cam::Operation>>,
    /// Its program begins with pulling the bar out, so it cannot run again on this part.
    pulls_bar: bool,
}

impl Made {
    /// The part of `job` after the program of `plan`.
    ///
    /// # Errors
    ///
    /// When the program has cut the part off. A web that is left is no hold either: a steel
    /// part of 0.27 kg, 60 mm long, on a web of Ø2 x 2 mm hangs down by about 60 µm (bending
    /// of a round bar, E = 210 GPa), and the scan would read that as size.
    pub fn of(job: &Job, plan: &Plan, turned: bool) -> Result<Made, &'static str> {
        let parts = |o: &intuicam_cam::Operation| o.kind == OperationKind::PartingOff;
        if plan.operations.iter().any(parts) {
            return Err(tr!(
                "No scan: the program cuts the part off, so nothing holds it true any more."
            ));
        }
        Ok(Made {
            job: Box::new(job.clone()),
            turned,
            jaws: plan.workpiece.chuck_face,
            operations: plan.operations.clone().into(),
            pulls_bar: plan.bar_stop.is_some(),
        })
    }
}

/// What is in the chuck.
#[derive(Clone)]
pub enum Subject {
    /// Nobody said.
    Unknown,
    /// A part from its drawing: a measurement report is made.
    Made(Made),
    /// A scanned part after its change: compared with what was wanted.
    Changed(Box<Wanted>),
}

/// The way of the beam. Every z is the beam's, from the zero of the work offset.
#[derive(Debug, Clone, PartialEq)]
pub struct ScanPath {
    /// Where it starts, near the jaws.
    pub back: f64,
    /// Where it ends, in front of the part or as far as the slide goes.
    pub front: f64,
    /// Where it stands still, back to front.
    pub stops: Vec<f64>,
    /// For how long (s).
    pub dwell: f64,
    /// The spindle's speed (1/min).
    pub rpm: f64,
    /// Widest gap (rad) between the angles a stop has to be seen from.
    pub max_gap: f64,
    /// [`Scanner::ahead`].
    pub ahead: f64,
    /// Where the tools wait (machine X, a radius, mm).
    pub tools_x: f64,
    /// The work offset, `G54` and so on.
    pub offset: &'static str,
}

impl ScanPath {
    /// The program that drives it.
    pub fn program(&self) -> String {
        let z = |beam: f64| mm(beam + self.ahead);
        let mut s = String::from("%\n(INTUIGUI SCAN)\n");
        let _ = writeln!(
            s,
            "(The beam runs {} mm in front of the tools)",
            mm(self.ahead)
        );
        s += "G7 G18 G21 G40 G49 G80 G90 G94\nM05\nM09\n";
        let _ = writeln!(s, "G00 G53 X{}", mm(2.0 * self.tools_x));
        let _ = writeln!(s, "{} G00 Z{}", self.offset, z(self.back));
        let _ = writeln!(s, "G97 S{} M03\nG04 P{}", mm(self.rpm), mm(SPIN_UP));
        let feed = mm(SPEED * 60.0);
        for stop in &self.stops {
            let _ = writeln!(s, "G01 Z{} F{feed}\nG04 P{}", z(*stop), mm(self.dwell));
        }
        let _ = writeln!(s, "G01 Z{} F{feed}\nM05\nM02\n%", z(self.front));
        s
    }

    /// The line of the last move in [`ScanPath::program`].
    fn last_move(&self) -> usize {
        let text = self.program();
        let last = text.lines().enumerate().filter(|(_, l)| l.contains("G01"));
        last.last().map_or(0, |(i, _)| i + 1)
    }

    /// Time from the beam at `z` to the end (s).
    pub fn seconds_from(&self, z: f64) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let stops = self.stops.iter().filter(|s| **s > z).count() as f64;
        (self.front - z.max(self.back)).max(0.0) / SPEED + stops * self.dwell
    }

    /// Time for all of it, without the way to the start (s).
    pub fn seconds(&self) -> f64 {
        SPIN_UP + self.seconds_from(self.back)
    }
}

/// The part in the frame of its set-up, or back again: a part turned round has its zero on
/// the other end, so z becomes −length − z.
fn turned(z: f64, length: f64) -> f64 {
    -length - z
}

/// The smallest and largest radius of `contour` between `back` and `front`, if it is there.
fn radii(contour: &[Zr], back: f64, front: f64) -> Option<(f64, f64)> {
    let ends = [contour.first(), contour.last()].map(|p| p.map_or(f64::NAN, |p| p.z));
    let mut range: Option<(f64, f64)> = None;
    let mut add = |r: f64| {
        range = Some(range.map_or((r, r), |(lo, hi)| (lo.min(r), hi.max(r))));
    };
    for w in contour.windows(2) {
        let (a, b) = if w[0].z >= w[1].z {
            (w[0], w[1])
        } else {
            (w[1], w[0])
        };
        if a.z < back || b.z > front {
            continue;
        }
        let face = a.z - b.z < 1e-12;
        // the faces at the ends of the part are no silhouette of their own
        if face && ends.contains(&a.z) {
            continue;
        }
        let at = |z: f64| {
            if face {
                a.r
            } else {
                a.r + (b.r - a.r) * (a.z - z) / (a.z - b.z)
            }
        };
        if face {
            add(a.r);
            add(b.r);
        } else {
            add(at(a.z.min(front)));
            add(at(b.z.max(back)));
        }
    }
    range
}

/// The outside of a part whose cylinders with a fit are in the middle of their tolerance,
/// which is where IntuiCAM machines them ([`FitRequest::target`]).
fn as_machined(job: &mut Job, mut outer: Vec<Zr>) -> Result<Vec<Zr>, String> {
    let a = job.analysis().map_err(|e| sentence(&e.to_string()))?;
    let (features, exact) = (a.features.clone(), a.exact.clone());
    for fit in &job.settings.fits {
        let fit = fit.resolved(exact.as_ref());
        let Some(target) = fit.target() else { continue };
        for f in fit.cylinders(&features) {
            if f.side != intuicam_analysis::features::Side::Outer {
                continue;
            }
            let on = |q: &&mut Zr| {
                q.z <= f.z_front + 1e-3
                    && q.z >= f.z_back - 1e-3
                    && (q.r - f.d_front / 2.0).abs() < 1e-3
            };
            outer.iter_mut().filter(on).for_each(|q| q.r = target / 2.0);
        }
    }
    Ok(outer)
}

/// What a scanner would write of a part that is exactly `contour`: its radii in steps of
/// 0.2 mm, off by up to 0.3 µm. The file says that it is simulated.
///
/// The uncertainty and what it leaves out are those of IntuiSCAN's own simulated scan
/// (IntuiCAM `tests/reference/scan/collar_shaft_gdt_profile.json`: median 3.0 µm). There is
/// no optics in this; IntuiSCAN has the simulation of the scanner.
pub fn simulate(contour: &[Zr], path: &ScanPath) -> MeasuredProfile {
    let first = (path.back / SPACING).ceil();
    let mut samples = Vec::new();
    for i in 0..4000_i32 {
        let z = (first + f64::from(i)) * SPACING;
        if z > path.front.min(-SPACING / 2.0) {
            break;
        }
        let Some((lo, hi)) = radii(contour, z - SPACING / 2.0, z + SPACING / 2.0) else {
            continue;
        };
        let off = 0.0003 * (f64::from(i) * 2.4).sin();
        let r = (lo + hi) / 2.0 + off;
        let seen = path.stops.iter().any(|s| (s - z).abs() < SPACING / 2.0);
        samples.push(Sample {
            z: Some(z),
            r_mean: Some(r),
            r_min: Some(lo + off - 0.0005),
            r_max: Some(hi + off + 0.0005),
            runout: Some(0.001),
            n: 25,
            u95_um: Some(3.0),
            // IntuiSCAN's bit for a step within the sample, from 20 µm on
            flags: u32::from(hi - lo > 0.020),
            ecc_phase: Some(0.0),
            form: seen.then_some(SectionForm {
                form_min: -0.0004,
                form_max: 0.0005,
                u_ecc_um: 0.15,
                sigma_um: 0.23,
                theta_gap: path.max_gap,
            }),
        });
    }
    let left_out = ["guideway", "datum-drift", "surface"];
    MeasuredProfile {
        format: PROFILE_FORMAT.into(),
        units: "mm".into(),
        axes: "ISO 841: z along spindle, r = radius".into(),
        calibration: tr!("none").into(),
        dz: Some(SPACING),
        samples,
        warnings: vec!["simulated by IntuiGUI from the planned part: not a measurement".into()],
        source: Some("sim".into()),
        u95_excludes: Some(left_out.map(String::from).to_vec()),
        surface: None,
    }
}

/// The scans in a folder with their size and age.
fn files(dir: &Path) -> HashMap<PathBuf, (u64, Option<std::time::SystemTime>)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return HashMap::new();
    };
    rd.filter_map(|e| {
        let e = e.ok()?;
        let m = e.metadata().ok()?;
        let p = e.path();
        is_scan(&p).then(|| (p, (m.len(), m.modified().ok())))
    })
    .collect()
}

/// What the page is to do after a frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// Nothing.
    None,
    /// Run this program.
    Run {
        /// Its file name.
        file: String,
        /// Its text.
        text: String,
    },
    /// Keep a scan, and its report.
    Save {
        /// Name without extension.
        stem: String,
        /// The profile.
        json: String,
        /// The report.
        pdf: Option<Vec<u8>>,
        /// Whether to open the scan as a part to change.
        open: bool,
    },
    /// Show the report that was saved.
    ShowReport,
    /// The operator has pushed the scanner forward. From now on the turret must not turn.
    InFront,
    /// Give tools another wear, and turn the part `again` where it can be put right.
    Correct {
        /// The tools with their new wear.
        tools: Vec<ToolValues>,
        /// Whether the program that turned the part comes next.
        again: bool,
    },
    /// The cycle is over.
    Close,
}

enum Stage {
    SetUp,
    /// The turret turns, so that long tools are out of the scanner's way.
    Turning {
        turn: Turn,
        /// The line of the last move.
        last: usize,
        since: Instant,
        ran: bool,
        program: String,
    },
    /// The operator takes out what is in the way and pushes the scanner forward.
    Push(Turn),
    /// The program was handed over; it was seen running or not yet.
    Running {
        path: Box<ScanPath>,
        since: Instant,
        ran: bool,
        /// The program as the controller names it.
        program: String,
        before: HashMap<PathBuf, (u64, Option<std::time::SystemTime>)>,
    },
    /// The carriage is through; the scanner still works on its file.
    Waiting {
        path: Box<ScanPath>,
        before: HashMap<PathBuf, (u64, Option<std::time::SystemTime>)>,
        looked: Instant,
        /// The new files at the last look: one whose size stands still is whole.
        seen: HashMap<PathBuf, (u64, Option<std::time::SystemTime>)>,
    },
    Done(Box<Report>),
}

/// A scan, from its set-up to its result.
pub struct ScanCycle {
    scanner: Scanner,
    subject: Subject,
    /// The outside in the frame of the set-up, front to back; empty for an unknown part.
    contour: Vec<Zr>,
    /// Length of the part, if it is known.
    length: Option<f64>,
    stops: Vec<f64>,
    dwell: f64,
    rpm: f64,
    max_gap: f64,
    /// Tolerances the stops cannot serve.
    not_served: Vec<String>,
    lathe: Option<MachineProfile>,
    /// The work offset's number.
    offset: u8,
    /// The part's name, for the files.
    name: String,
    header: intuicam_report::Header,
    /// Serial number of the part, or the name of an unknown one.
    serial: String,
    /// Distance of the jaws from the front face, as typed, for an unknown part.
    jaws: String,
    stage: Stage,
    error: Option<String>,
    /// Where the report was saved.
    pub saved: Option<PathBuf>,
    /// The wear was corrected after this scan.
    pub(crate) corrected: bool,
    /// Whether the scanner stands in front (the page keeps this, also over a restart).
    pub in_front: bool,
}

impl ScanCycle {
    /// Prepares the scan of `subject` on the lathe named `lathe`.
    ///
    /// # Errors
    ///
    /// Why it cannot be scanned.
    pub fn new(
        scanner: Scanner,
        mut subject: Subject,
        name: &str,
        lathe: Option<&str>,
        offset: u8,
        header: intuicam_report::Header,
    ) -> Result<ScanCycle, String> {
        let (rpm, _) = scan_stops::speed(FRAMES, RPM).map_err(|e| sentence(&e.to_string()))?;
        let mut c = ScanCycle {
            scanner,
            subject: Subject::Unknown,
            contour: Vec::new(),
            length: None,
            stops: Vec::new(),
            dwell: 0.0,
            rpm,
            max_gap: 0.0,
            not_served: Vec::new(),
            lathe: MachineProfile::builtin()
                .into_iter()
                .find(|m| Some(m.name.as_str()) == lathe),
            offset,
            name: name.into(),
            serial: header.serial.clone(),
            header,
            jaws: String::new(),
            stage: Stage::SetUp,
            error: None,
            saved: None,
            corrected: false,
            in_front: false,
        };
        match &mut subject {
            Subject::Unknown => {}
            Subject::Changed(w) => {
                c.contour.clone_from(&w.contour);
                c.length = c.contour.last().map(|p| -p.z);
            }
            Subject::Made(m) => {
                let e = |e: intuicam_project::JobError| sentence(&e.to_string());
                let p = m.job.finished().map_err(e)?.profile;
                let options = StopOptions {
                    frame_rate_hz: FRAMES,
                    rpm: RPM,
                    back_limit: (!m.turned).then_some(m.jaws + CLEAR),
                };
                let s = m.job.scan_stops(options).map_err(e)?;
                let at = |z: f64| if m.turned { turned(z, p.length) } else { z };
                let outer = as_machined(&mut m.job, p.outer)?;
                c.contour = outer.iter().map(|q| Zr::new(at(q.z), q.r)).collect();
                c.stops = s.stops.iter().map(|q| at(q.z)).collect();
                if m.turned {
                    c.contour.reverse();
                }
                c.stops.sort_by(f64::total_cmp);
                (c.dwell, c.rpm, c.max_gap) = (s.dwell_s, s.rpm, s.max_gap_rad);
                let why = |n: scan_stops::NotServed| format!("{}: {}", n.tolerance, n.why);
                c.not_served = s.not_served.into_iter().map(why).collect();
                c.length = Some(p.length);
            }
        }
        c.subject = subject;
        Ok(c)
    }

    /// Face of the jaws, once it is known.
    fn jaws(&self) -> Option<f64> {
        match &self.subject {
            Subject::Made(m) => Some(m.jaws),
            Subject::Changed(w) => Some(w.jaws),
            Subject::Unknown => number(&self.jaws).filter(|v| *v > CLEAR).map(|v| -v),
        }
    }

    /// How far an unknown part was said to stand out of the jaws (mm).
    pub fn stands_out(&self) -> Option<f64> {
        matches!(self.subject, Subject::Unknown)
            .then(|| self.jaws().map(|z| -z))
            .flatten()
    }

    /// Whether the carriage may be moving for it.
    pub fn is_running(&self) -> bool {
        matches!(self.stage, Stage::Running { .. } | Stage::Turning { .. })
    }

    /// The result, once it is there.
    pub fn report(&self) -> Option<&Report> {
        match &self.stage {
            Stage::Done(r) => Some(r),
            _ => None,
        }
    }

    /// The tools to correct after this scan, for a part that is still in the chuck. A simulated
    /// scan measured nothing.
    fn to_correct(&self, r: &Report) -> Vec<Correction> {
        match &self.subject {
            Subject::Made(m) if !r.simulated => corrections(&r.rows, &m.operations),
            _ => Vec::new(),
        }
    }

    /// Says which tools to correct by how much, and offers it.
    fn correct(&self, ui: &mut Ui, r: &Report, table: Option<&[ToolEntry]>, idle: bool) -> Ask {
        let found = self.to_correct(r);
        if found.is_empty() {
            return Ask::None;
        }
        if self.corrected {
            muted(ui, tr!("The wear is corrected for the next part."));
            return Ask::None;
        }
        let mut tools = Vec::new();
        for c in &found {
            let sizes = c.sizes.join(", ");
            let tool = c.tool;
            let entry = table.and_then(|t| t.iter().find(|e| e.number == tool));
            let (Some(change), Some(entry)) = (c.change, entry) else {
                ui.label(tr!(
                    "T{tool} finished {sizes}. One correction cannot bring them all inside their \
                     limits."
                ));
                continue;
            };
            let wear = set_tools::corrected(entry.x_wear, change, 0.0);
            if set_tools::too_worn(wear, entry.z_wear) {
                ui.label(tr!(
                    "T{tool} finished {sizes}. That is too much for wear: touch the tool off again."
                ));
                continue;
            }
            let by = format!("{:.3}", change.abs());
            ui.label(if change < 0.0 {
                tr!("T{tool} finished {sizes}. With another wear it cuts them {by} mm thinner.")
            } else {
                tr!("T{tool} finished {sizes}. With another wear it leaves them {by} mm thicker.")
            });
            tools.push(set_tools::with_wear(entry, wear, entry.z_wear));
        }
        // a part with a size that is too small, or one that stays outside, is not turned again
        let pulls = matches!(&self.subject, Subject::Made(m) if m.pulls_bar);
        let again = tools.len() == found.len() && !pulls && !found.iter().any(|c| c.too_small);
        let label = if again {
            tr!("Correct the wear and turn it again")
        } else {
            tr!("Correct the wear for the next part")
        };
        let wide = ui.available_width();
        if !tools.is_empty()
            && !crate::lock::gate(ui, wide)
            && button(ui, label, Role::Mandatory, wide, idle)
        {
            return Ask::Correct { tools, again };
        }
        Ask::None
    }

    /// The way of the beam on the machine as it is, or what is missing for it.
    pub fn path(&self, status: &MachineStatus) -> Result<ScanPath, String> {
        let lathe = self.lathe.as_ref().ok_or(tr!(
            "IntuiCAM does not know this lathe, so its slides are not known."
        ))?;
        let limits = lathe
            .travel
            .and_then(|t| t.x_limits.zip(t.z_limits))
            .ok_or(tr!("The travel of this lathe's slides is not known."))?;
        let on = status.state == MachineState::On;
        let homed = !status.homed.is_empty() && status.homed.iter().all(|(_, h)| *h);
        if !on || !homed {
            return Err(tr!("Switch the machine on and home it first.").into());
        }
        if !status.lid_shut() {
            return Err(tr!("Shut the lid first.").into());
        }
        if status.work_offset_number() != Some(self.offset) {
            return Err(tr!("The work offset is not the part's.").into());
        }
        let jaws = self.jaws().ok_or(tr!("Say how far the part stands out."))?;
        // where the slide is with the beam on the part's zero
        let machine = tools::value(&status.work_offset, Axis::Z);
        let reach = |ahead: f64| limits.1.max - machine - ahead;
        // only this turret's place for the scanner in front is known (IntuiLATHE)
        let two_places = lathe.turret_geometry.is_some();
        let near = self.scanner.ahead - scan_turret::SHIFT;
        let front_place = self.in_front || (two_places && reach(self.scanner.ahead) < CLEAR - 1e-6);
        let ahead = if front_place {
            near
        } else {
            self.scanner.ahead
        };
        if front_place && reach(ahead) < CLEAR - 1e-6 {
            return Err(tr!(
                "The scanner does not reach the front of the part, not even from its front \
                 place. Put the part {} mm deeper into the chuck.",
                mm((CLEAR - reach(ahead)).ceil())
            ));
        }
        let zero = machine + ahead;
        let part = self.length.map_or(jaws, |l| -l);
        let back = (jaws + CLEAR).max(part).max(limits.1.min - zero);
        let front = (2.0 * CLEAR).min(limits.1.max - zero);
        if front <= back {
            return Err(
                tr!("The scanner does not reach the part. Is the zero on its front?").into(),
            );
        }
        let on_way = |z: &f64| *z > back && *z < front;
        Ok(ScanPath {
            back,
            front,
            stops: self.stops.iter().copied().filter(on_way).collect(),
            dwell: self.dwell,
            rpm: self.rpm,
            max_gap: self.max_gap,
            ahead,
            tools_x: match lathe.tool_change_position {
                // the disc is lifted clear of the scanner
                _ if front_place => limits.0.max,
                Some(p) => p.r,
                None => limits.0.max - 1.0,
            },
            offset: WORK_OFFSETS
                .get(usize::from(self.offset).wrapping_sub(1))
                .copied()
                .unwrap_or(WORK_OFFSETS[0]),
        })
    }

    /// The controller was told to run the scan as `program`.
    pub fn started(&mut self, program: String) {
        if let Stage::Running { program: p, .. } | Stage::Turning { program: p, .. } =
            &mut self.stage
        {
            *p = program;
        }
    }

    /// The scan cannot be started or kept.
    pub fn failed(&mut self, why: String) {
        self.error = Some(why);
        if self.is_running() {
            self.stage = Stage::SetUp;
        }
    }

    /// Watches the scan's program and, after it, the scanner's folder.
    pub fn observe(&mut self, s: &MachineStatus) {
        match &mut self.stage {
            Stage::Running {
                path,
                since,
                ran,
                program,
                before,
            } => {
                let here = s.program.as_deref() == Some(program.as_str());
                if s.program_state != ProgramState::Idle {
                    *ran |= here;
                } else if *ran {
                    // a program that was stopped reports line 0, one that ended its last move
                    if here && s.program_line as usize >= path.last_move() {
                        self.stage = Stage::Waiting {
                            path: path.clone(),
                            before: std::mem::take(before),
                            looked: Instant::now(),
                            seen: HashMap::new(),
                        };
                    } else {
                        self.failed(tr!("The scan was stopped before its end.").into());
                    }
                } else if since.elapsed() > START {
                    self.failed(tr!("The scan did not start. See the messages.").into());
                }
            }
            Stage::Waiting {
                path,
                before,
                looked,
                seen,
            } => match &self.scanner.source {
                Source::Simulated { unknown } => {
                    let p = if matches!(self.subject, Subject::Unknown) {
                        let mut p = MeasuredProfile::from_json(unknown);
                        if let Ok(p) = &mut p {
                            let there = |s: &Sample| s.z.is_some_and(|z| z >= path.back);
                            p.samples.retain(there);
                        }
                        p.map_err(|e| said(&e))
                    } else {
                        Ok(simulate(&self.contour, path))
                    };
                    let path = path.clone();
                    self.take(p, &path);
                }
                Source::Folder(dir) => {
                    if looked.elapsed() < LOOK {
                        return;
                    }
                    *looked = Instant::now();
                    let mut now = files(dir);
                    now.retain(|p, m| before.get(p) != Some(m));
                    let whole = now.iter().filter(|(p, m)| seen.get(*p) == Some(m));
                    let newest = whole.max_by_key(|(_, m)| m.1).map(|(p, _)| p.clone());
                    *seen = now;
                    if let Some(file) = newest {
                        let read = std::fs::read_to_string(&file)
                            .map_err(|e| e.to_string())
                            .and_then(|t| MeasuredProfile::from_json(&t).map_err(|e| said(&e)))
                            .map_err(|e| format!("{}: {e}", file.display()));
                        let path = path.clone();
                        self.take(read, &path);
                    }
                }
            },
            Stage::Turning {
                turn,
                last,
                since,
                ran,
                program,
            } => {
                let here = s.program.as_deref() == Some(program.as_str());
                if s.program_state != ProgramState::Idle {
                    *ran |= here;
                } else if *ran {
                    if here && s.program_line as usize >= *last {
                        self.stage = Stage::Push(turn.clone());
                    } else {
                        self.failed(tr!("The turret was stopped before its end.").into());
                    }
                } else if since.elapsed() > START {
                    self.failed(tr!("The turret did not turn. See the messages.").into());
                }
            }
            Stage::SetUp | Stage::Push(_) | Stage::Done(_) => {}
        }
    }

    /// Whether the scanner has to be pushed forward before `path` can be driven.
    fn to_push(&self, path: &ScanPath) -> bool {
        !self.in_front && path.ahead < self.scanner.ahead - 1e-9
    }

    /// Makes the result of a profile.
    fn take(&mut self, profile: Result<MeasuredProfile, String>, path: &ScanPath) {
        self.header.serial = self.serial.trim().into();
        let made = profile.and_then(|p| {
            let mut few = Vec::new();
            for stop in &path.stops {
                let near = |s: &&Sample| s.z.is_some_and(|z| (z - stop).abs() < 0.6 * p.spacing());
                let gap = p.samples.iter().find(near).and_then(|s| s.form);
                if gap.is_none_or(|f| f.theta_gap > path.max_gap + 1e-9) {
                    few.push(*stop);
                }
            }
            let mut r = match &mut self.subject {
                Subject::Unknown => Report::of_unknown(p),
                Subject::Changed(w) => Report::of_changed(w, p),
                Subject::Made(m) => Report::of_made(m, p, &self.header, &self.name)?,
            };
            if !few.is_empty() {
                // the same speed would show the same angles again
                self.rpm *= 1.01;
                let at: Vec<String> = few.iter().map(|z| mm(-z)).collect();
                r.notes.push(tr!(
                    "{} mm behind the front the part was seen from too few angles to judge its \
                     form. Scan again: the spindle then turns a little faster.",
                    at.join(", ")
                ));
            }
            if path.ahead < self.scanner.ahead - 1e-9 {
                r.notes.push(
                    tr!(
                        "Scanned with the scanner in front: it does not see the spindle's own ring \
                     there, so how true the part runs to the spindle is not known."
                    )
                    .into(),
                );
            }
            if path.front < 0.0 {
                r.notes.push(tr!(
                    "The scanner does not reach the first {} mm of the part.",
                    mm(-path.front)
                ));
            }
            Ok(r)
        });
        match made {
            Ok(r) => self.stage = Stage::Done(Box::new(r)),
            Err(e) => {
                self.error = Some(sentence(&e));
                self.stage = Stage::SetUp;
            }
        }
    }

    /// The name for the files of this scan.
    fn stem(&self) -> String {
        let plain = |s: &str| -> String {
            let ok = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
            s.trim()
                .chars()
                .map(|c| if ok(c) { c } else { '_' })
                .collect()
        };
        match self.subject {
            Subject::Unknown => plain(&self.serial),
            _ => format!("{}-{}", plain(&self.name), plain(&self.serial)),
        }
    }

    /// What will be kept once the scan is there, for [`Ask::Save`].
    fn keep(&self, r: &Report, open: bool) -> Ask {
        serde_json::to_string(&r.profile).map_or(Ask::None, |json| Ask::Save {
            stem: self.stem(),
            json,
            pdf: r.pdf.clone(),
            open,
        })
    }

    /// Draws the step the scan is at.
    ///
    /// `table` is the machine's tool table.
    pub fn ui(&mut self, ui: &mut Ui, status: &MachineStatus, table: Option<&[ToolEntry]>) -> Ask {
        let path = self.path(status);
        // what stands below the picture
        let below = match &self.stage {
            Stage::Done(_) => 330.0,
            Stage::SetUp if path.as_ref().is_ok_and(|p| self.to_push(p)) => 330.0,
            _ => 240.0,
        };
        let h = (ui.available_height() - below).max(120.0);
        let beam = match &self.stage {
            Stage::Running { path, .. } => {
                Some(tools::value(&status.work_position, Axis::Z) - path.ahead)
            }
            _ => None,
        };
        let shown = match &self.stage {
            Stage::Running { path, .. } | Stage::Waiting { path, .. } => Some((**path).clone()),
            Stage::SetUp | Stage::Turning { .. } | Stage::Push(_) => path.clone().ok(),
            Stage::Done(_) => None,
        };
        self.drawing(ui, h, shown.as_ref(), beam);
        ui.add_space(space::S);
        if let Stage::Done(_) = &self.stage {
            let idle = status.program_state == ProgramState::Idle;
            return self.result(ui, table, idle);
        }
        match &self.stage {
            Stage::Running { path, .. } => {
                let z = beam.unwrap_or(path.back);
                let left = path.seconds_from(z);
                ui.label(tr!("The scanner runs along the part."));
                #[allow(clippy::cast_possible_truncation)]
                let done = (1.0 - left / path.seconds_from(path.back)) as f32;
                ui.add(egui::ProgressBar::new(done.clamp(0.0, 1.0)).desired_height(16.0));
                muted(ui, &tr!("About {left:.0} s left. Stop ends the scan."));
                return Ask::None;
            }
            Stage::Waiting { .. } => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr!("The scanner works out the profile."));
                });
                let mut ask = Ask::None;
                if button(ui, tr!("Do not wait"), Role::Neutral, 200.0, true) {
                    ask = Ask::Close;
                }
                return ask;
            }
            Stage::Turning { turn, .. } => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr!("The turret turns to station {}.", turn.station));
                });
                return Ask::None;
            }
            Stage::Push(turn) => {
                let turn = turn.clone();
                return self.push(ui, &turn);
            }
            Stage::SetUp | Stage::Done(_) => {}
        }
        match path {
            Ok(p) if self.to_push(&p) => self.turn(ui, status, table),
            path => self.set_up(ui, status, path),
        }
    }

    /// Asks for what only the operator knows.
    fn names(&mut self, ui: &mut Ui) {
        let unknown = matches!(self.subject, Subject::Unknown);
        ui.horizontal(|ui| {
            if unknown {
                field(
                    ui,
                    tr!("Front face to jaws"),
                    &mut self.jaws,
                    "mm",
                    Keys::Number,
                );
                ui.add_space(space::S);
                field(
                    ui,
                    tr!("Name of the part"),
                    &mut self.serial,
                    "",
                    Keys::Words,
                );
            } else {
                field(ui, tr!("Serial number"), &mut self.serial, "", Keys::Words);
            }
        });
    }

    /// A part too long for the scanner's usual place: how the turret will stand, and what has
    /// to come out of it. Said each time, before anything moves.
    fn turn(&mut self, ui: &mut Ui, status: &MachineStatus, table: Option<&[ToolEntry]>) -> Ask {
        ui.label(tr!(
            "This part stands out further than the scanner sees from its usual place. The \
             scanner goes nearer to the turret for it."
        ));
        let turn = match (&self.lathe, table) {
            (Some(l), Some(t)) => scan_turret::turn(l, t, status.tool),
            _ => Err(tr!("The machine's tool table is not read yet.").into()),
        };
        if let Ok(t) = &turn {
            tools_in_the_way(ui, t);
        }
        error_note(
            ui,
            self.error
                .as_deref()
                .or(turn.as_ref().err().map(String::as_str)),
            tr!("The tools go out, the spindle stops, then the turret turns. Is the way free?"),
        );
        self.names(ui);
        let idle = status.program_state == ProgramState::Idle;
        let named = !self.serial.trim().is_empty();
        let (go, back) = ui
            .horizontal(|ui| {
                let w = (ui.available_width() - 2.0 * space::S) / 2.0;
                let ok = turn.is_ok() && idle && named;
                (
                    button(ui, tr!("Turn the turret"), Role::Mandatory, w, ok),
                    button(ui, tr!("Back"), Role::Neutral, w, true),
                )
            })
            .inner;
        if back {
            return Ask::Close;
        }
        let (Ok(turn), Some(lathe), true) = (turn, &self.lathe, go) else {
            return Ask::None;
        };
        let text = turn_program(lathe, turn.tool);
        let moves = text.lines().enumerate().filter(|(_, l)| l.contains("G53"));
        self.error = None;
        self.stage = Stage::Turning {
            last: moves.last().map_or(0, |(i, _)| i + 1),
            turn,
            since: Instant::now(),
            ran: false,
            program: String::new(),
        };
        Ask::Run {
            file: format!(
                "scan-turret-{}.ngc",
                &intuicam_job::sha256_hex(text.as_bytes())[..12]
            ),
            text,
        }
    }

    /// The operator's part of it, with the spindle and the turret at rest.
    fn push(&mut self, ui: &mut Ui, turn: &Turn) -> Ask {
        tools_in_the_way(ui, turn);
        ui.label(tr!(
            "Loosen the hand lever at the scanner's foot, push the scanner towards the turret \
             to the stop, and tighten the lever."
        ));
        let label = if turn.take_out.is_empty() {
            tr!("The scanner is in front")
        } else {
            tr!("The tools are out, the scanner is in front")
        };
        let (go, back) = ui
            .horizontal(|ui| {
                let w = ui.available_width() - 2.0 * space::S;
                (
                    button(ui, label, Role::Mandatory, w * 0.7, true),
                    button(ui, tr!("Back"), Role::Neutral, w * 0.3, true),
                )
            })
            .inner;
        if go {
            self.in_front = true;
            self.stage = Stage::SetUp;
            return Ask::InFront;
        }
        if back {
            return Ask::Close;
        }
        Ask::None
    }

    /// The path, what it needs, and the button that starts it.
    fn set_up(
        &mut self,
        ui: &mut Ui,
        status: &MachineStatus,
        path: Result<ScanPath, String>,
    ) -> Ask {
        let simulated = matches!(self.scanner.source, Source::Simulated { .. });
        let hint = match &path {
            Ok(p) => tr!(
                "The tools go out to machine X {}. The spindle turns at {:.0} rpm. The carriage \
                 goes to Z {}, then to Z {}, in about {:.0} s.",
                mm(p.tools_x),
                p.rpm,
                mm(p.back + p.ahead),
                mm(p.front + p.ahead),
                p.seconds()
            ),
            Err(e) => e.clone(),
        };
        ui.label(tr!("Is the way free, the lid closed and the coolant off?"));
        error_note(ui, self.error.as_deref(), &hint);
        if simulated {
            muted(
                ui,
                tr!("The scanner is simulated: the result says nothing about a real part."),
            );
        }
        for n in &self.not_served {
            muted(ui, &tr!("Will not be judged: {n}."));
        }
        self.names(ui);
        let idle = status.program_state == ProgramState::Idle;
        let ok = path.is_ok() && idle && !self.serial.trim().is_empty();
        let (go, back) = ui
            .horizontal(|ui| {
                let w = (ui.available_width() - 2.0 * space::S) / 2.0;
                (
                    button(ui, tr!("Start the scan"), Role::Mandatory, w, ok),
                    button(ui, tr!("Back"), Role::Neutral, w, true),
                )
            })
            .inner;
        if back {
            return Ask::Close;
        }
        let Some(path) = path.ok().filter(|_| go) else {
            return Ask::None;
        };
        self.error = None;
        self.saved = None;
        let text = path.program();
        let before = match &self.scanner.source {
            Source::Folder(d) => files(d),
            Source::Simulated { .. } => HashMap::new(),
        };
        self.stage = Stage::Running {
            path: Box::new(path),
            since: Instant::now(),
            ran: false,
            program: String::new(),
            before,
        };
        Ask::Run {
            file: format!(
                "scan-{}.ngc",
                &intuicam_job::sha256_hex(text.as_bytes())[..12]
            ),
            text,
        }
    }

    /// What the scan showed, and what to do with it.
    fn result(&mut self, ui: &mut Ui, table: Option<&[ToolEntry]>, idle: bool) -> Ask {
        let Stage::Done(r) = &self.stage else {
            return Ask::None;
        };
        // kept as soon as it is there, whatever the operator does next
        if self.saved.is_none() && self.error.is_none() {
            return self.keep(r, matches!(self.subject, Subject::Unknown));
        }
        let mut ask = Ask::None;
        let room = (ui.available_height() - design::TOUCH_MIN - space::M).max(48.0);
        egui::ScrollArea::vertical()
            .id_salt("scan-result")
            .max_height(room)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                error_note(ui, self.error.as_deref(), "");
                r.headline_ui(ui);
                ask = self.correct(ui, r, table, idle);
                r.ui(ui);
            });
        let has_pdf = r.pdf.is_some();
        let mut again = false;
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 3.0 * space::S) / 3.0;
            if has_pdf {
                if button(
                    ui,
                    tr!("Open the report"),
                    Role::Mandatory,
                    w,
                    self.saved.is_some(),
                ) {
                    ask = Ask::ShowReport;
                }
            } else if button(ui, tr!("Change it further"), Role::Mandatory, w, true) {
                ask = self.keep(r, true);
            }
            again = button(ui, tr!("Scan again"), Role::Neutral, w, true);
            if button(ui, tr!("Done"), Role::Neutral, w, true) {
                ask = Ask::Close;
            }
        });
        if again {
            self.stage = Stage::SetUp;
            self.error = None;
            self.corrected = false;
        }
        ask
    }

    /// The half section with the jaws, the way of the beam and where it is now; after the
    /// scan, the surfaces in the colour of their result.
    fn drawing(&self, ui: &mut Ui, height: f32, path: Option<&ScanPath>, beam: Option<f64>) {
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        let th = intuicam_theme::current(ui.ctx()).view;
        let ink = design::palette(ui.ctx()).ink;
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, th.background.c());
        let report = self.report();
        let measured: Vec<Zr> = match report {
            Some(r) if self.contour.is_empty() => r.outline(),
            _ => Vec::new(),
        };
        let contour = if self.contour.is_empty() {
            &measured
        } else {
            &self.contour
        };
        let jaws = self.jaws();
        let back = jaws
            .unwrap_or(-60.0)
            .min(contour.last().map_or(0.0, |q| q.z))
            - 12.0;
        let front = path.map_or(2.0, |p| p.front.max(2.0));
        let top = contour.iter().map(|q| q.r).fold(12.0, f64::max);
        let area = Rect::from_min_max(
            rect.min + Vec2::new(16.0, 40.0),
            rect.max - Vec2::new(24.0, 24.0),
        );
        #[allow(clippy::cast_possible_truncation)]
        let k = (area.width() / (front - back) as f32).min(area.height() / top as f32);
        #[allow(clippy::cast_possible_truncation)]
        let at = |z: f64, r: f64| {
            Pos2::new(
                area.right() - ((front - z) as f32) * k,
                area.bottom() - (r as f32) * k,
            )
        };
        let mut mesh = egui::Mesh::default();
        for q in contour {
            #[allow(clippy::cast_possible_truncation)]
            let n = mesh.vertices.len() as u32;
            mesh.colored_vertex(at(q.z, 0.0), th.stock.c());
            mesh.colored_vertex(at(q.z, q.r), th.stock.c());
            if n > 0 {
                mesh.add_triangle(n - 2, n - 1, n);
                mesh.add_triangle(n - 1, n, n + 1);
            }
        }
        p.add(Shape::mesh(mesh));
        let outline = contour.iter().map(|q| at(q.z, q.r)).collect();
        p.add(Shape::line(outline, Stroke::new(1.5, th.section.c())));
        if let Some(z) = jaws {
            let r = radii(contour, z - 0.1, z + 0.1).map_or(0.0, |r| r.0);
            let jaw = Rect::from_min_max(
                Pos2::new(at(back, 0.0).x, rect.top() + 8.0),
                Pos2::new(at(z, 0.0).x, at(z, r).y),
            );
            p.rect(
                jaw,
                0.0,
                th.jaw.c(),
                Stroke::new(1.0, th.chuck_line.c()),
                egui::StrokeKind::Inside,
            );
        }
        p.add(Shape::dashed_line(
            &[at(back, 0.0), at(front, 0.0)],
            Stroke::new(1.0, th.section.c()),
            10.0,
            5.0,
        ));
        if let Some(way) = path {
            let light = th.picked.c();
            let y = rect.top() + 22.0;
            let x = |z: f64| at(z, 0.0).x;
            let tip = Pos2::new(x(way.front), y);
            p.line_segment([Pos2::new(x(way.back), y), tip], Stroke::new(2.0, light));
            let wing = |up: f32| tip + Vec2::new(-12.0, 5.0 * up);
            let head = vec![tip, wing(1.0), wing(-1.0)];
            p.add(Shape::convex_polygon(head, light, Stroke::NONE));
            for s in &way.stops {
                p.circle_filled(Pos2::new(x(*s), y), 4.0, light);
            }
            let z = beam.unwrap_or(way.back).clamp(back, front);
            let line = [Pos2::new(x(z), rect.top()), Pos2::new(x(z), rect.bottom())];
            p.line_segment(line, Stroke::new(3.0, light));
        }
        if let Some(r) = report {
            let mut taken: Vec<Rect> = Vec::new();
            for row in &r.rows {
                let Some([z_front, z_back]) = row.at else {
                    continue;
                };
                let radius = row.asked / 2.0;
                let c: Color32 = report::role(row.decision).swatch(ui.ctx()).fill;
                p.line_segment(
                    [at(z_back, radius), at(z_front, radius)],
                    Stroke::new(5.0, c),
                );
                let galley = p.layout_no_wrap(
                    // the table has the limits
                    row.label.split(" ±").next().unwrap_or_default().into(),
                    text::small(),
                    ink,
                );
                let mid = at(f64::midpoint(z_back, z_front), radius);
                let min = mid - Vec2::new(galley.size().x / 2.0, galley.size().y + 6.0);
                let mut place = Rect::from_min_size(min, galley.size());
                while taken.iter().any(|t| t.expand(3.0).intersects(place)) {
                    place = place.translate(Vec2::new(0.0, -galley.size().y - 2.0));
                }
                p.galley(place.min, galley, ink);
                taken.push(place);
            }
        }
        let simulated = matches!(self.scanner.source, Source::Simulated { .. });
        if report.map_or(simulated, |r| r.simulated) {
            p.text(
                Pos2::new(rect.left() + 8.0, rect.bottom() - 4.0),
                Align2::LEFT_BOTTOM,
                tr!("Simulated scan, not a real part"),
                text::small(),
                ink,
            );
        }
    }
}

/// Turns the turret to `tool`, with the spindle at rest and the slide out as far as it goes.
fn turn_program(lathe: &MachineProfile, tool: u32) -> String {
    let out = lathe.travel.and_then(|t| t.x_limits).map_or(0.0, |x| x.max);
    let change = lathe.tool_change_position.map_or(out, |p| p.r);
    format!(
        "%\n(INTUIGUI TURRET FOR A SCAN)\nG7 G18 G21 G40 G49 G80 G90 G94\nM05\nM09\n\
         G00 G53 X{}\nT{tool} M06\nG00 G53 X{}\nM02\n%",
        mm(2.0 * change),
        mm(2.0 * out)
    )
}

/// Which tools have to come out before the scanner goes forward, and which may stay.
fn tools_in_the_way(ui: &mut Ui, t: &Turn) {
    if t.take_out.is_empty() && t.look.is_empty() {
        let stay: Vec<String> = t.stay.iter().map(|l| l.station.to_string()).collect();
        ui.label(if stay.is_empty() {
            tr!("No tool is in its way.").to_string()
        } else {
            tr!(
                "No tool has to come out: with station {} at the work, the long tool in station \
                 {} passes beside it.",
                t.station,
                stay.join(tr!(" and "))
            )
        });
        return;
    }
    design::marked(ui, Role::Abnormal, space::S, |ui, ink| {
        ui.set_width(ui.available_width());
        for l in &t.take_out {
            let or = if l.tools.len() > 1 {
                tr!(", or the one that stands there instead")
            } else {
                ""
            };
            let tool = l.tools.first().map_or("", String::as_str);
            ui.label(
                RichText::new(tr!("Take out of station {}: {tool}{or}.", l.station)).color(ink),
            );
        }
        for l in &t.look {
            ui.label(
                RichText::new(tr!(
                    "Nobody knows how long this is: {l}. Take it out if it stands more than \
                     41 mm out of the disc."
                ))
                .color(ink),
            );
        }
    });
}

/// The reminder while the scanner stands in front. True once it is back.
pub fn push_back(ui: &mut Ui) -> bool {
    design::marked(ui, Role::Abnormal, space::S, |ui, ink| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new(tr!(
                "The scanner stands in front. Push it back to its stop and tighten the lever. \
                 Until then no program runs and the turret does not turn."
            ))
            .color(ink),
        );
    });
    action(ui, tr!("The scanner is back"), true)
}

/// The offer after a program has ended: the button, or why there is none.
pub fn offer(ui: &mut Ui, subject: Result<&str, &str>) -> bool {
    match subject {
        Ok(label) => action(ui, label, true),
        Err(why) => {
            ui.label(RichText::new(why).color(design::palette(ui.ctx()).ink_muted));
            false
        }
    }
}
