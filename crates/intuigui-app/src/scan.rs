//! An existing part, read from its scan and changed on the program page (roadmap backlog 8,
//! steps 8.2 to 8.4; issue #67): see the surfaces with their measured sizes, tap one,
//! change it, and get a program that cuts only the difference.
//!
//! The scan is IntuiSCAN's `profile-v1.json`. Reading it as surfaces and planning the
//! change are IntuiCAM's (`intuicam_project::scan_part`, `intuicam_project::rework`); this
//! page asks for the holding and the change, and shows what is cut. The program goes
//! through the same release gate as a program posted from an IntuiCAM project.
//!
//! The screen takes one step at a time: how the part is held (the scanner cannot see the
//! jaws), then the surface, then its new size.

use std::path::{Path, PathBuf};

use egui::{Align2, Button, Color32, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, Vec2};
use intuicam_analysis::features::Side as Surface;
use intuicam_analysis::{Feature, FeatureKind};
use intuicam_geom::lathe::Zr;
use intuicam_project::hollow::Inside;
use intuicam_project::rework::{self, Clamping, Edit, End, Rework, ReworkError};
use intuicam_project::scan::MeasuredProfile;
use intuicam_project::scan_part::{ScannedFeature, ScannedPart};
use intuicam_project::{FitRequest, Settings};
use intuicam_tooling::ToolKind;
use intuicam_tooling::thread::{COARSE, FINE, MetricThread};
use intuigui_core::intuicam::say;
use intuigui_words::tr;

use serde::{Deserialize, Serialize};

use crate::bores::{self, Step};
use crate::design::{self, Role, space, text};
use crate::pad::{self, Keys, Side};
use crate::scan_cycle::Wanted;
use intuigui_protocol::WORK_OFFSETS;

/// What marks a file as a scan: IntuiSCAN's `format` value, near the start of the file.
const FORMAT: &str = "intuiscan-profile";

/// What marks a file of saved changes. It must not contain [`FORMAT`], or the page would
/// list the file as a scan.
const SAVED_FORMAT: &str = "intuigui-scan-changes";

/// The version of [`Saved`] this program writes and reads.
const SAVED_VERSION: u32 = 1;

/// The changes to a scanned part as saved beside its scan (issue #91), so they are there
/// after a restart. No standard covers this file: it is IntuiGUI's own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Saved {
    format: String,
    version: u32,
    /// SHA-256 of the scan file the changes belong to.
    scan_sha256: String,
    /// The front diameter of every surface (mm). The changes name surfaces by their
    /// number, so they are only used where the scan is still read as the same surfaces.
    surfaces_mm: Vec<f64>,
    /// IntuiCAM's name of the material.
    material: String,
    clamping: Clamping,
    /// What the operator said about the inside. Files from before the page asked have none,
    /// and then it is asked for (issue #105).
    #[serde(default)]
    inside: Option<Inside>,
    edits: Vec<Edit>,
    /// When it was cut since the scan, oldest first (issue #106).
    #[serde(default)]
    cuts: Vec<Cut>,
    /// Where the zero was put for a new front face (issue #113).
    #[serde(default)]
    zero: Option<ZeroSet>,
}

/// A work offset that has its zero on the new front face.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct ZeroSet {
    /// The work offset and its `Z`. Once the machine has another one, this no longer holds.
    at: Zero,
    /// How far behind the scanned front face the zero is (mm).
    behind: f64,
}

/// The work offset in use.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Zero {
    /// 1 for `G54` ([`intuigui_protocol::MachineStatus::work_offset_number`]).
    pub number: u8,
    /// Its `Z` (mm). Along `+Z` is away from the chuck (ISO 841).
    pub z: f64,
}

impl Zero {
    /// Whether both are the same, to the 0.1 µm controllers write offsets with.
    fn is(self, o: Zero) -> bool {
        self.number == o.number && (self.z - o.z).abs() < 2e-4
    }
}

/// A program that cut into the part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    /// File name of the program, which differs for every program text.
    pub program: String,
    /// When its first cut began, in seconds since 1970-01-01 UTC.
    pub began_unix: u64,
    /// How it ended.
    pub end: CutEnd,
}

/// How a cut ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CutEnd {
    /// Not seen: it still runs, or the screen was closed or the power lost.
    NotSeen,
    /// The program ran to its last move.
    Finished,
    /// It stopped before.
    Stopped,
}

/// `2026-12-23 11:40 UTC`, as ISO 8601 orders it.
fn date(unix: u64) -> String {
    // the civil calendar in years that begin in March, so a leap day is a year's last
    let (days, rest) = (unix / 86_400 + 719_468, unix % 86_400);
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let march = (5 * day + 2) / 153;
    let month = if march < 10 { march + 3 } else { march - 9 };
    format!(
        "{:04}-{month:02}-{:02} {:02}:{:02} UTC",
        era * 400 + year + u64::from(month <= 2),
        day - (153 * march + 2) / 5 + 1,
        rest / 3_600,
        rest % 3_600 / 60
    )
}

/// The time now, `2026-12-23 11:40:05` (UTC).
pub(crate) fn now() -> String {
    let s = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    date(s).replace(" UTC", &format!(":{:02}", s % 60))
}

/// Where the changes to the scan at `path` are saved: `part.changes.json` for `part.json`.
pub fn saved_path(path: &Path) -> PathBuf {
    path.with_extension("changes.json")
}

/// Width of a number field, px.
const FIELD: f32 = 96.0;

/// Height of the list of materials, px: it ends inside a row, so it is seen to go on.
pub(crate) const MENU: f32 = 368.0;

/// Width of the button that ends step 1, px.
const DONE: f32 = 170.0;
/// Width of the buttons for the steps of a bore, px.
const STEP_CHOICE: f32 = 64.0;

/// Height kept free under the drawing for the step, px: a line of text, a hint and two
/// rows of controls. A step that needs more takes it from the drawing.
const STEP: f32 = 134.0;

/// The least the drawing shrinks to, px.
const DRAWING: f32 = 112.0;

/// Whether the `.json` file at `path` is a scan (its first bytes name IntuiSCAN's format).
pub fn is_scan(path: &Path) -> bool {
    use std::io::Read as _;
    if !is_json(path) {
        return false;
    }
    let mut head = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(512).read_to_end(&mut head))
        .is_ok()
        && String::from_utf8_lossy(&head).contains(FORMAT)
}

/// As [`is_scan`], for a file held in memory as `text`.
pub fn is_scan_text(path: &Path, text: &str) -> bool {
    let head = &text.as_bytes()[..text.len().min(512)];
    is_json(path) && String::from_utf8_lossy(head).contains(FORMAT)
}

fn is_json(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
}

/// A program made from the changes, with the manifest its release gate reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    /// File name of the program. It differs for every program text, so a controller that
    /// holds an earlier version is never taken to hold this one.
    pub file: String,
    /// The program.
    pub text: String,
    /// IntuiCAM's manifest of it (`.intuijob`).
    pub manifest: String,
}

/// A new groove as typed.
#[derive(Debug, Clone, Default)]
struct GrooveForm {
    from: String,
    width: String,
    floor: String,
}

/// The edge of a surface to break, as typed.
#[derive(Debug, Clone, Default)]
struct EdgeForm {
    end: End,
    round: bool,
    size: String,
}

/// A thread as chosen and typed; no length is as far as the tool gets.
#[derive(Debug, Clone, Default)]
struct ThreadForm {
    thread: Option<MetricThread>,
    length: String,
}

/// The ISO 261 threads that can be cut on a surface which cleans up at `largest` mm with an
/// insert for one of the pitches `cuts` takes: the largest first, and of one size the
/// coarse one first. Sizes under two thirds of the surface are left out.
fn threads_for(largest: f64, cuts: impl Fn(f64) -> bool) -> Vec<MetricThread> {
    let coarse = COARSE.iter().map(|&(d, p)| (d, p, true));
    let fine = FINE
        .iter()
        .flat_map(|(d, ps)| ps.iter().map(|p| (*d, *p, false)));
    let mut v: Vec<_> = coarse
        .chain(fine)
        .filter(|&(d, p, _)| d >= largest * 2.0 / 3.0 && cuts(p))
        .map(|(d, p, coarse)| (MetricThread::new(d, p, false), coarse))
        // the crest is under the nominal size (ISO 965-1, position g)
        .filter(|(t, _)| t.cut_diameters().0 <= largest)
        .collect();
    v.sort_by(|(a, ac), (b, bc)| {
        let by_size = b.diameter.total_cmp(&a.diameter);
        by_size.then(bc.cmp(ac)).then(b.pitch.total_cmp(&a.pitch))
    });
    v.into_iter().map(|(t, _)| t).collect()
}

/// What is being asked about the picked surface, beyond its size.
#[derive(Debug, Clone)]
enum Form {
    Groove(GrooveForm),
    Edge(EdgeForm),
    /// How much comes off the shoulder in front of it, or how far from the front it then is.
    Shoulder {
        off: String,
        length: String,
    },
    /// The radius left in the corner behind it.
    Fillet(String),
    Thread(ThreadForm),
    /// How much comes off the front face; no surface is picked for it.
    Face(String),
}

/// A scanned part open on the program page.
pub struct OpenScan {
    /// The scan as read, to tell a new scan of the same name from this one.
    json: String,
    part: ScannedPart,
    settings: Settings,
    stem: String,
    /// Distance of the jaws from the front face and the length they grip, as typed.
    jaws: String,
    gripped: String,
    held: Option<Clamping>,
    /// Whether the part is hollow, once it was said: the scanner sees the outside only.
    hollow: Option<bool>,
    /// The steps of the bore, as typed, never empty, and the one on the page.
    bores: Vec<Step>,
    bore: usize,
    /// Whether the material was chosen. Until then `settings` holds IntuiCAM's default,
    /// which is never planned with.
    material_chosen: bool,
    /// Height the current step took in the last frame, px.
    step_height: f32,
    selected: Option<usize>,
    size: String,
    form: Option<Form>,
    edits: Vec<Edit>,
    rework: Option<Rework>,
    error: Option<String>,
    /// Changes saved earlier, until the operator goes on with them or starts again.
    offered: Option<Saved>,
    /// When the part was cut since the scan.
    cuts: Vec<Cut>,
    /// The work offset now, as the controller reports it.
    zero_now: Option<Zero>,
    /// The one that is known to have its zero on the new front face.
    zero: Option<ZeroSet>,
    /// The one that was asked for and is not reported yet.
    zero_asked: Option<ZeroSet>,
    /// Whether a zero was asked for in this frame.
    zero_wanted: bool,
    /// The operator goes on with the scan although the part was cut.
    old_scan: bool,
    /// Show the part and its changes; otherwise the toolpath and the program.
    pub show_part: bool,
}

/// A number typed with a point or a comma.
pub(crate) fn number(s: &str) -> Option<f64> {
    s.trim()
        .replace(',', ".")
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite())
}

/// A size as typed for the surface `feature`: a diameter (`19.6`) or a fit (`19 h6`).
fn size_edit(feature: usize, typed: &str) -> Option<Edit> {
    let bare = typed.trim().trim_start_matches(['Ø', 'ø', '⌀']);
    match number(bare) {
        Some(diameter) => Some(Edit::Diameter { feature, diameter }),
        None => {
            FitRequest::parse(&format!("Ø{}", bare.trim())).map(|fit| Edit::Fit { feature, fit })
        }
    }
}

fn feature_of(e: &Edit) -> Option<usize> {
    match e {
        Edit::Diameter { feature, .. }
        | Edit::Fit { feature, .. }
        | Edit::Thread { feature, .. } => Some(*feature),
        _ => None,
    }
}

/// Whether `a` and `b` set the same thing, so that one takes the other's place.
fn same_thing(a: &Edit, b: &Edit) -> bool {
    let edge = |e: &Edit| match e {
        Edit::Chamfer { feature, end, .. } | Edit::Round { feature, end, .. } => {
            Some((*feature, *end))
        }
        _ => None,
    };
    let shoulder = |e: &Edit| match e {
        Edit::Shoulder { feature, .. } => Some(*feature),
        _ => None,
    };
    let fillet = |e: &Edit| match e {
        Edit::Fillet { feature, .. } => Some(*feature),
        _ => None,
    };
    let same = |a: Option<usize>, b| a.is_some() && a == b;
    same(feature_of(a), feature_of(b))
        || same(shoulder(a), shoulder(b))
        || same(fillet(a), fillet(b))
        || matches!((a, b), (Edit::Face { .. }, Edit::Face { .. }))
        || (edge(a).is_some() && edge(a) == edge(b))
}

/// A length without trailing zeros, to 1 µm.
pub(crate) fn mm(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The largest size that cleans up, rounded down, so the size shown is always accepted.
pub(crate) fn largest_shown(v: f64) -> String {
    mm((v * 1e3).floor() / 1e3)
}

impl OpenScan {
    /// Reads a scan.
    ///
    /// # Errors
    ///
    /// Why the text is not a usable scan.
    pub fn read(name: &str, json: &str) -> Result<OpenScan, String> {
        let profile = MeasuredProfile::from_json(json).map_err(|e| said(&e))?;
        let part = ScannedPart::from_profile(&profile).map_err(|e| said(&e))?;
        let mut settings = Settings::default();
        settings.post.program_name = format!("{}_REWORK", name.to_ascii_uppercase());
        Ok(OpenScan {
            json: json.to_string(),
            part,
            settings,
            stem: name.to_string(),
            jaws: String::new(),
            gripped: String::new(),
            held: None,
            hollow: None,
            bores: vec![Step::default()],
            bore: 0,
            material_chosen: false,
            step_height: STEP,
            selected: None,
            size: String::new(),
            form: None,
            edits: Vec::new(),
            rework: None,
            error: None,
            offered: None,
            cuts: Vec::new(),
            zero_now: None,
            zero: None,
            zero_asked: None,
            zero_wanted: false,
            old_scan: false,
            show_part: true,
        })
    }

    /// The changes as a file ([`saved_path`]), once the part is held.
    pub fn saved(&self) -> Option<String> {
        let s = Saved {
            format: SAVED_FORMAT.into(),
            version: SAVED_VERSION,
            scan_sha256: intuicam_job::sha256_hex(self.json.as_bytes()),
            surfaces_mm: self.surfaces(),
            material: self.settings.material.id.clone(),
            clamping: self.held?,
            inside: self.inside(),
            edits: self.edits.clone(),
            cuts: self.cuts.clone(),
            zero: self.zero,
        };
        serde_json::to_string_pretty(&s).ok()
    }

    fn surfaces(&self) -> Vec<f64> {
        self.part.features.iter().map(|f| f.d_front).collect()
    }

    /// Offers the changes saved in `text`, if they were made to this very scan; otherwise
    /// says why not. Nothing is planned before the operator confirms them.
    pub fn offer(&mut self, text: &str) {
        let same = |a: &[f64], b: &[f64]| {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
        };
        let saved = serde_json::from_str::<Saved>(text);
        if let Ok(s) = &saved
            && s.scan_sha256 == intuicam_job::sha256_hex(self.json.as_bytes())
        {
            // whatever becomes of the changes, the part was cut and the zero moved
            self.cuts.clone_from(&s.cuts);
            self.zero = s.zero;
        }
        let why_not = match saved {
            Ok(s) if s.format != SAVED_FORMAT || s.version != SAVED_VERSION => {
                tr!("Changes saved by another version of IntuiGUI are not used.")
            }
            Ok(s) if s.scan_sha256 != intuicam_job::sha256_hex(self.json.as_bytes()) => {
                tr!(
                    "The part was scanned again. The changes saved for the earlier scan are not used."
                )
            }
            Ok(s)
                if !same(&s.surfaces_mm, &self.surfaces())
                    || intuicam_tooling::builtin_material(&s.material).is_none() =>
            {
                tr!("The saved changes do not fit this version of IntuiCAM and are not used.")
            }
            Ok(s) => {
                self.offered = Some(s);
                return;
            }
            Err(_) => tr!("The saved changes cannot be read and are not used."),
        };
        self.error = Some(why_not.into());
    }

    /// A program has begun to cut the part: its scan is out of date from here on.
    pub fn cut_began(&mut self, program: &str, unix: u64) {
        self.old_scan = false;
        self.cuts.push(Cut {
            program: program.into(),
            began_unix: unix,
            end: CutEnd::NotSeen,
        });
    }

    /// The program that cut last has ended.
    pub fn cut_ended(&mut self, end: CutEnd) {
        if let Some(c) = self.cuts.last_mut() {
            c.end = end;
        }
    }

    /// What the last program was to make of the part, to compare a new scan with (issue #67).
    pub fn wanted(&self) -> Option<Wanted> {
        let r = self.rework.as_ref()?;
        // the program counts from the front face it leaves
        let moved = |z: f64| z + r.faced;
        let contour: Vec<Zr> = r.contour.iter().map(|p| Zr::new(moved(p.z), p.r)).collect();
        let mut fits = Vec::new();
        let mut features = Vec::new();
        for e in &self.edits {
            let (nominal, [front, back], kind) = match e {
                Edit::Diameter { feature, diameter } => {
                    let f = self.part.features.get(*feature)?;
                    (*diameter, [f.z_front, f.z_back], f.kind)
                }
                Edit::Fit { feature, fit } => {
                    fits.push(fit.clone());
                    let f = self.part.features.get(*feature)?;
                    (fit.diameter(), [f.z_front, f.z_back], f.kind)
                }
                Edit::Groove {
                    z_front,
                    z_back,
                    diameter,
                } => (*diameter, [*z_front, *z_back], FeatureKind::Groove),
                _ => continue,
            };
            let ends = [moved(front).min(0.0), moved(back)];
            features.push(Feature {
                kind,
                side: Surface::Outer,
                z_front: ends[0],
                z_back: ends[1],
                d_front: nominal,
                d_back: nominal,
                depth: 0.0,
                profile: ends.map(|z| Zr::new(z, nominal / 2.0)).to_vec(),
            });
        }
        Some(Wanted {
            contour,
            features,
            fits,
            thread_zones: r.plan.thread_zones.clone(),
            quality: self.settings.quality,
            jaws: moved(self.held?.chuck_face_z),
        })
    }

    /// Takes over how the part stands in the chuck from the scan just made: the jaws are
    /// `jaws` mm behind the front face.
    pub(crate) fn stands_out(&mut self, jaws: f64) {
        self.jaws = mm(jaws);
    }

    /// When the part was cut since the scan, oldest first.
    pub fn cuts(&self) -> &[Cut] {
        &self.cuts
    }

    /// Whether the part was cut since the scan, and the operator has not said to go on
    /// with the old scan. Nothing runs before that.
    pub fn is_outdated(&self) -> bool {
        !self.cuts.is_empty() && !self.old_scan
    }

    /// Takes the work offset the controller reports. True when it is the one asked for.
    pub fn sees_zero(&mut self, now: Option<Zero>) -> bool {
        self.zero_now = now;
        let arrived = self.zero_asked.filter(|a| now.is_some_and(|n| n.is(a.at)));
        if arrived.is_some() {
            self.zero = arrived;
            self.zero_asked = None;
        }
        arrived.is_some()
    }

    /// The `Z` the operator wants the work offset to have, once.
    pub fn take_zero(&mut self) -> Option<f64> {
        std::mem::take(&mut self.zero_wanted).then_some(self.zero_asked?.at.z)
    }

    /// How far the zero still has to go towards the chuck (mm; negative: away from it), so
    /// that it is on the front face the program counts from. A zero that was set otherwise
    /// is taken to be on the scanned face.
    pub fn zero_is_off(&self) -> Option<f64> {
        let known = self
            .zero
            .filter(|z| self.zero_now.is_some_and(|n| n.is(z.at)));
        let off = self.faced() - known.map_or(0.0, |z| z.behind);
        (off.abs() > 1e-6).then_some(off)
    }

    /// What comes off the front face (mm).
    fn faced(&self) -> f64 {
        self.rework.as_ref().map_or(0.0, |r| r.faced)
    }

    /// What holds back the program although there is one, if anything does.
    pub fn holds_back(&self) -> bool {
        self.is_outdated() || (self.rework.is_some() && self.zero_is_off().is_some())
    }

    /// Whether this was read from the same scan.
    pub fn is_of(&self, json: &str) -> bool {
        self.json == json
    }

    /// The program of the changes made so far, planned again.
    pub fn remake(&mut self) -> Option<Made> {
        let edits = self.edits.clone();
        self.plan(self.held?, edits).flatten()
    }

    /// The part as scanned.
    pub fn part(&self) -> &ScannedPart {
        &self.part
    }

    /// The changes so far.
    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }

    /// The planned change.
    pub fn rework(&self) -> Option<&Rework> {
        self.rework.as_ref()
    }

    /// What has to be done next before there is a program to run.
    pub fn next_step(&self) -> &'static str {
        if self.offered.is_some() {
            tr!("Go on or start again.")
        } else if self.held.is_none() {
            if self.lengths().is_some() && self.hollow.is_none() {
                tr!("Say whether the part is hollow.")
            } else if self.lengths().is_some() && self.inside().is_none() {
                tr!("Say how wide the bore is.")
            } else if self.lengths().is_some() && !self.material_chosen {
                tr!("Choose the material.")
            } else {
                tr!("Say how the part is held.")
            }
        } else if self.is_outdated() {
            tr!("Scan the part again.")
        } else if self.zero_is_off().is_some() {
            tr!("Put the zero on the front face.")
        } else {
            tr!("Change a surface of the part.")
        }
    }

    /// The two lengths of step 1, once both are usable.
    fn lengths(&self) -> Option<(f64, f64)> {
        number(&self.jaws)
            .zip(number(&self.gripped))
            .filter(|(j, g)| *j > 0.0 && *g > 0.0)
    }

    /// How long the part is: up to the end of the length in the jaws.
    fn length(&self) -> Option<f64> {
        self.lengths().map(|(jaws, gripped)| jaws + gripped)
    }

    /// What is inside the part, once it was said. Nothing is assumed.
    pub fn inside(&self) -> Option<Inside> {
        if !self.hollow? {
            return Some(Inside::Solid);
        }
        bores::bores(&self.bores, self.length()).map(Inside::Bored)
    }

    /// The material speeds and feeds are planned for, once it is chosen.
    pub fn material(&self) -> Option<&str> {
        self.material_chosen
            .then_some(self.settings.material.name.as_str())
    }

    /// Plans `edits` held as `held` and posts the program. Keeps the state as it was
    /// when that is not possible, and says why.
    fn plan(&mut self, held: Clamping, edits: Vec<Edit>) -> Option<Option<Made>> {
        let inside = self.inside()?;
        let made = if edits.is_empty() {
            Ok(None)
        } else {
            rework::plan(&self.settings, &self.part, held, &inside, &edits)
                .map_err(|e| match e {
                    ReworkError::TooLarge { asked, largest, .. } => tr!(
                        "Ø{} is too large: turning only removes material. Ø{} is the \
                         largest it can become",
                        mm(asked),
                        largest_shown(largest)
                    ),
                    e => e.to_string(),
                })
                .and_then(|r| {
                    let (program, readback) = r.post(&self.settings).map_err(|e| e.to_string())?;
                    let file = format!(
                        "{}-{}.ngc",
                        self.stem,
                        &intuicam_job::sha256_hex(program.text.as_bytes())[..12]
                    );
                    let manifest = r
                        .manifest(&self.settings, &file, &program, &readback)
                        .to_json();
                    let text = program.text.clone();
                    Ok(Some((
                        r,
                        Made {
                            file,
                            text,
                            manifest,
                        },
                    )))
                })
        };
        match made {
            Ok(made) => {
                self.held = Some(held);
                self.edits = edits;
                self.error = None;
                let (rework, made) = made.unzip();
                self.rework = rework;
                Some(made)
            }
            Err(e) => {
                self.error = Some(sentence(&e));
                None
            }
        }
    }

    /// The edits with `new` in place of an earlier one of the same thing.
    fn with(&self, new: Edit) -> Vec<Edit> {
        let mut v = self.edits.clone();
        match v.iter().position(|e| same_thing(e, &new)) {
            Some(i) => v[i] = new,
            None => v.push(new),
        }
        v
    }

    fn describe(&self, e: &Edit) -> String {
        let old = |f: usize| {
            self.part
                .features
                .get(f)
                .map_or_else(String::new, |f| mm(f.d_front))
        };
        match e {
            Edit::Diameter { feature, diameter } => {
                tr!("Ø{} to Ø{}", old(*feature), mm(*diameter))
            }
            Edit::Fit { feature, fit } => tr!("Ø{} to {fit}", old(*feature)),
            Edit::Groove {
                z_front,
                z_back,
                diameter,
            } => tr!(
                "Groove Ø{}, {} wide, {} from the front",
                mm(*diameter),
                mm(z_front - z_back),
                mm(-z_front)
            ),
            Edit::Chamfer {
                feature,
                width,
                end,
            } => tr!(
                "Chamfer {} × 45°, {end} edge of Ø{}",
                mm(*width),
                old(*feature),
                end = crate::words::end(*end)
            ),
            Edit::Round {
                feature,
                radius,
                end,
            } => tr!(
                "Radius {}, {end} edge of Ø{}",
                mm(*radius),
                old(*feature),
                end = crate::words::end(*end)
            ),
            Edit::Shoulder { feature, depth } => {
                tr!("{} off the shoulder of Ø{}", mm(*depth), old(*feature))
            }
            Edit::Thread {
                feature,
                thread,
                length,
            } => {
                let over = length.map_or_else(String::new, |l| tr!(", {} long", mm(l)));
                tr!("{} on Ø{}{over}", thread.designation(), old(*feature))
            }
            Edit::Fillet { feature, radius } => {
                tr!("Fillet {} behind Ø{}", mm(*radius), old(*feature))
            }
            Edit::Face { depth } => tr!("{} off the front face", mm(*depth)),
        }
    }

    /// The list of changes, each with a button that takes it back. `Some` when the
    /// program changed.
    pub fn changes(&mut self, ui: &mut Ui, enabled: bool) -> Option<Option<Made>> {
        let mut undo = None;
        for (i, e) in self.edits.iter().enumerate() {
            let what = self.describe(e);
            let row = egui::vec2(ui.available_width(), design::TOUCH_MIN);
            let right = egui::Layout::right_to_left(egui::Align::Center);
            ui.allocate_ui_with_layout(row, right, |ui| {
                let b = Button::new(RichText::new(tr!("Undo")).font(text::body()))
                    .min_size(egui::vec2(0.0, design::TOUCH_MIN));
                let r = ui.add_enabled(enabled, b);
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, enabled, tr!("Undo {what}"))
                });
                if r.clicked() {
                    undo = Some(i);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(&what).font(text::body())).wrap());
                });
            });
        }
        let i = undo?;
        let held = self.held?;
        let mut edits = self.edits.clone();
        edits.remove(i);
        self.plan(held, edits)
    }

    /// The part above, the next step below. `Some` when the program changed. `enabled` is
    /// false while a program runs.
    pub fn ui(&mut self, ui: &mut Ui, enabled: bool) -> Option<Option<Made>> {
        let step = self.step_height.max(STEP);
        let h = (ui.available_height() - step - 3.0 * space::S).max(DRAWING);
        self.drawing(ui, h, enabled);
        ui.add_space(space::S);
        let mut out = None;
        let shown = egui::ScrollArea::vertical()
            .id_salt("scan-step")
            .max_height(ui.available_height() - space::S)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if !enabled {
                    ui.label(tr!(
                        "The part can be changed again when the program has ended."
                    ));
                    return;
                }
                out = if let Some(s) = self.offered.clone() {
                    self.go_on(ui, &s)
                } else if self.held.is_none() {
                    self.holding(ui)
                } else if self.is_outdated() {
                    self.already_cut(ui);
                    None
                } else {
                    self.change(ui)
                };
            });
        if (shown.content_size.y - self.step_height).abs() > 0.5 {
            // the drawing gives way in the next frame
            self.step_height = shown.content_size.y;
            ui.ctx().request_repaint();
        }
        out
    }

    /// Why the last step was refused; otherwise `hint`.
    fn error_or(&self, ui: &mut Ui, hint: &str) {
        error_note(ui, self.error.as_deref(), hint);
    }

    /// Changes from an earlier time: use them or not. The jaws may have been opened since,
    /// so they are shown and never taken for granted.
    fn go_on(&mut self, ui: &mut Ui, s: &Saved) -> Option<Option<Made>> {
        let material = intuicam_tooling::builtin_material(&s.material)?;
        let n = s.edits.len();
        ui.label(match n {
            0 => tr!("This part was set up before.").to_string(),
            1 => tr!("This part has 1 saved change.").to_string(),
            n => tr!("This part has {n} saved changes."),
        });
        muted(
            ui,
            &tr!(
                "{}, jaws {} mm behind the front face, {} mm in the jaws.",
                say(&material.name),
                mm(-s.clamping.chuck_face_z),
                mm(s.clamping.gripped_mm)
            ),
        );
        self.error_or(
            ui,
            &self.last_cut().unwrap_or_else(|| {
                tr!("Is it still held like this, and not cut since the scan? If not, start again.")
                    .into()
            }),
        );
        let (go_on, again) = two(ui, tr!("Go on with these"), true, tr!("Start again"));
        // under the buttons: a long list scrolls without pushing them out of view
        for e in &s.edits {
            muted(ui, &self.describe(e));
        }
        if again {
            self.offered = None;
            self.error = None;
        } else if go_on {
            self.settings.material = material;
            self.material_chosen = true;
            self.jaws = mm(-s.clamping.chuck_face_z);
            self.gripped = mm(s.clamping.gripped_mm);
            let Some(inside) = &s.inside else {
                // saved before the page asked: everything else is kept
                self.edits = s.edits.clone();
                self.offered = None;
                self.error = Some(tr!("Please also say whether the part is hollow.").into());
                return None;
            };
            self.say_inside(inside);
            let made = self.plan(s.clamping, s.edits.clone());
            if made.is_some() {
                self.offered = None;
            }
            return made;
        }
        None
    }

    /// When the part was cut last, in a sentence.
    fn last_cut(&self) -> Option<String> {
        self.cuts.last().map(|c| {
            tr!(
                "It was cut on {}{}",
                date(c.began_unix),
                match c.end {
                    CutEnd::Finished => tr!(", to the end of the program."),
                    CutEnd::Stopped => tr!(". The program stopped before its end."),
                    CutEnd::NotSeen => tr!(". How that ended is not known."),
                }
            )
        })
    }

    /// The part was cut since the scan: a new scan is due.
    fn already_cut(&mut self, ui: &mut Ui) {
        ui.label(tr!("This part was cut since the scan. Scan it again."));
        self.error_or(ui, &self.last_cut().unwrap_or_default());
        muted(
            ui,
            tr!(
                "The old scan still shows the part before that. Its program can run again, for \
             example after a tool's offset was corrected."
            ),
        );
        if button(
            ui,
            tr!("Go on with the old scan"),
            Role::Neutral,
            280.0,
            true,
        ) {
            self.old_scan = true;
        }
    }

    /// Fills in what was said about the inside before.
    fn say_inside(&mut self, inside: &Inside) {
        self.hollow = Some(!inside.bores().is_empty());
        if !inside.bores().is_empty() {
            self.bores = bores::steps(inside.bores(), self.length());
            self.bore = 0;
        }
    }

    /// Which step of the bore is typed, which end it opens at, and room for another.
    fn steps_of_the_bore(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            // three bores and what can be done with them, in German too
            ui.spacing_mut().button_padding.x = 10.0;
            if self.bores.len() > 1 {
                for i in 0..self.bores.len() {
                    if choice_of(ui, &tr!("Bore {}", i + 1), self.bore == i, STEP_CHOICE) {
                        self.bore = i;
                    }
                }
            }
            let back = self.bores[self.bore].back;
            if choice_of(ui, tr!("From the back"), back, STEP_CHOICE) {
                self.bores[self.bore].back = !back;
            }
            let full = self.bores.iter().all(|b| !b.diameter.trim().is_empty());
            if self.bores.len() < bores::MOST
                && button(ui, tr!("Another bore"), Role::Neutral, STEP_CHOICE, full)
            {
                self.bore = self.bores.len();
                self.bores.push(Step::default());
            }
            if self.bores.len() > 1 && button(ui, tr!("Remove"), Role::Neutral, STEP_CHOICE, true) {
                self.bores.remove(self.bore);
                self.bore = self.bore.min(self.bores.len() - 1);
            }
        });
    }

    /// Step 1: the jaws, the inside and the material.
    fn holding(&mut self, ui: &mut Ui) -> Option<Option<Made>> {
        ui.label(match (self.hollow, self.length()) {
            (Some(true), Some(l)) if self.bores[self.bore].back => {
                tr!(
                    "The depth counts from the back end, {} mm behind the front.",
                    mm(l)
                )
            }
            (Some(true), _) if self.bores[self.bore].back => {
                tr!("The back end is where the length in the jaws ends.").into()
            }
            (Some(true), _) => tr!("A bore without a depth goes right through the part.").into(),
            _ => tr!("The scanner sees the outside only. How is the part held?").to_string(),
        });
        self.error_or(ui, "");
        ui.horizontal(|ui| {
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
                tr!("In the jaws"),
                &mut self.gripped,
                "mm",
                Keys::Number,
            );
        });
        ui.horizontal(|ui| {
            for (hollow, label) in [(false, tr!("Solid")), (true, tr!("Hollow"))] {
                if choice(ui, label, self.hollow == Some(hollow)) {
                    self.hollow = Some(hollow);
                }
            }
            if self.hollow == Some(true) {
                let b = &mut self.bores[self.bore];
                field(ui, tr!("Bore Ø"), &mut b.diameter, "", Keys::Number);
                field(ui, tr!("Depth"), &mut b.depth, "mm", Keys::Number);
            }
        });
        if self.hollow == Some(true) {
            self.steps_of_the_bore(ui);
        }
        let lengths = self.lengths();
        let ok = lengths.is_some() && self.inside().is_some() && self.material_chosen;
        let mut done = false;
        ui.horizontal(|ui| {
            let l = muted(ui, tr!("Material"));
            let chosen = self
                .material()
                .map_or(tr!("Choose it").into(), say)
                .into_owned();
            // a box of its own: a long name is cut off there instead of widening the page
            let room = egui::vec2(
                ui.available_width() - DONE - space::M - space::S,
                design::TOUCH_MIN,
            );
            let row = egui::Layout::left_to_right(egui::Align::Center);
            let menu = ui.allocate_ui_with_layout(room, row, |ui| {
                egui::ComboBox::from_id_salt("scan-material")
                    .selected_text(chosen)
                    .width(room.x)
                    .height(MENU)
                    .truncate()
                    .show_ui(ui, |ui| {
                        for m in intuicam_tooling::builtin_materials() {
                            let on = self.material_chosen && m.id == self.settings.material.id;
                            if ui.selectable_label(on, say(&m.name)).clicked() {
                                self.settings.material = m;
                                self.material_chosen = true;
                            }
                        }
                    })
                    .response
            });
            menu.inner.labelled_by(l.id);
            done = button(ui, tr!("Held like this"), Role::Mandatory, DONE, ok);
        });
        if done && let Some((jaws, gripped_mm)) = lengths {
            let held = Clamping {
                chuck_face_z: -jaws,
                gripped_mm,
            };
            return self.plan(held, self.edits.clone());
        }
        None
    }

    /// Steps 2 and 3: a surface and its new size.
    fn change(&mut self, ui: &mut Ui) -> Option<Option<Made>> {
        let Some((i, f)) = self
            .selected
            .and_then(|i| Some((i, self.part.features.get(i)?.clone())))
        else {
            if let Some(form) = self.form.take() {
                // the only form without a surface is the one of the front face
                return self.form(ui, 0, form);
            }
            if let Some(off) = self.zero_is_off() {
                self.zero_step(ui, off);
                self.other_steps(ui);
                return None;
            }
            ui.label(tr!("Tap a surface to change it."));
            let hint = self.rework.as_ref().map_or_else(String::new, |r| {
                let wall = r.wall.map_or_else(String::new, |w| {
                    tr!(" The thinnest wall is {:.2} mm.", w.thickness)
                });
                tr!(
                    "Red is cut away ({:.0} mm³). Every other surface stays as it is.{wall}",
                    r.removed_mm3
                )
            });
            // also why a change could not be taken back
            self.error_or(ui, &hint);
            self.other_steps(ui);
            return None;
        };
        let Some(m) = f.measured.filter(|_| editable(&f)) else {
            ui.label(RichText::new(name(&f)).font(text::body()).strong());
            muted(
                ui,
                tr!(
                    "This edge was estimated, not measured, and changes only with the surfaces \
                 beside it."
                ),
            );
            return None;
        };
        // a refusal takes the title's room; the drawing still marks the surface
        if self.error.is_none() {
            ui.label(
                RichText::new(tr!(
                    "{}, measured to ±{} mm",
                    name(&f),
                    mm(m.uncertainty_mm)
                ))
                .font(text::body())
                .strong(),
            );
        }
        if let Some(form) = self.form.take() {
            return self.form(ui, i, form);
        }
        let hint = tr!(
            "Largest possible: Ø{} (it runs out by {} mm). Or a fit: 19 h6.",
            largest_shown(m.cleans_up_at_mm),
            mm(m.runout_mm)
        );
        self.error_or(ui, &hint);
        let mut edit = None;
        let turn = ui
            .horizontal(|ui| {
                let largest = m.cleans_up_at_mm;
                field(
                    ui,
                    tr!("New diameter"),
                    &mut self.size,
                    "mm",
                    Keys::Size { largest },
                );
                edit = size_edit(i, &self.size);
                action(ui, tr!("Change it"), edit.is_some())
            })
            .inner;
        if f.depth <= 0.0 {
            let mut forms = vec![
                (tr!("Groove"), Form::Groove(GrooveForm::default())),
                (tr!("Edge"), Form::Edge(EdgeForm::default())),
                (tr!("Thread"), Form::Thread(ThreadForm::default())),
            ];
            let (front, back) = self.rises(i);
            if back {
                forms.push((tr!("Fillet"), Form::Fillet(String::new())));
            }
            if front {
                forms.push((
                    tr!("Shoulder"),
                    Form::Shoulder {
                        off: String::new(),
                        length: String::new(),
                    },
                ));
            }
            let more = ui
                .horizontal(|ui| {
                    #[allow(clippy::cast_precision_loss)]
                    let n = forms.len() as f32;
                    let w = (ui.available_width() - n * space::S) / n;
                    let mut taken = None;
                    for (label, form) in forms {
                        if button(ui, label, Role::Neutral, w, true) {
                            taken = Some(form);
                        }
                    }
                    taken
                })
                .inner;
            if more.is_some() {
                self.form = more;
                self.error = None;
                return None;
            }
        }
        if turn && let Some(e) = edit {
            return self.add(e);
        }
        None
    }

    /// What can be done without picking a surface.
    fn other_steps(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if button(
                ui,
                tr!("Change holding or material"),
                Role::Neutral,
                280.0,
                true,
            ) {
                self.held = None;
            }
            let w = ui.available_width() - space::S;
            if button(ui, tr!("Face the front end"), Role::Neutral, w, true) {
                let now = self.edits.iter().find_map(|e| match e {
                    Edit::Face { depth } => Some(mm(*depth)),
                    _ => None,
                });
                self.form = Some(Form::Face(now.unwrap_or_default()));
                self.error = None;
            }
        });
    }

    /// The program counts from the front face it leaves, `off` mm further towards the chuck
    /// than the zero is: move the zero there, or hear that it is there. A zero moved twice
    /// would cut too deep, so where it was put is kept.
    fn zero_step(&mut self, ui: &mut Ui, off: f64) {
        let faced = self.faced();
        ui.label(if faced > 0.0 {
            tr!("The program's zero is the new front face.")
        } else {
            tr!("The front face stays now, so the zero has to go back to it.")
        });
        let to = self.zero_now.map(|n| Zero { z: n.z - off, ..n });
        let hint = self.zero_now.zip(to).map_or_else(
            || tr!("The machine does not say where the zero is.").to_string(),
            |(n, to)| {
                let word = WORK_OFFSETS
                    .get(usize::from(n.number).wrapping_sub(1))
                    .copied()
                    .unwrap_or(tr!("The offset"));
                tr!(
                    "{word} Z goes from {:.3} to {:.3}, {} the chuck.",
                    n.z,
                    to.z,
                    if off > 0.0 {
                        tr!("towards")
                    } else {
                        tr!("away from")
                    }
                )
            },
        );
        self.error_or(ui, &hint);
        let label = tr!("Move the zero {} mm", mm(off.abs()));
        let wide = ui.available_width() - space::S;
        let can = !crate::lock::gate(ui, wide) && to.is_some();
        let (go, there) = two(ui, &label, can, tr!("It is there already"));
        let at = if go { to } else { self.zero_now };
        if (go || there)
            && let Some(at) = at
        {
            self.zero_asked = Some(ZeroSet { at, behind: faced });
            self.zero_wanted = go;
        }
    }

    /// Whether the part steps up to surface `i` from the front, so that it has a shoulder
    /// there, and whether it steps up behind it. An edge or a radius in between belongs to
    /// the step.
    fn rises(&self, i: usize) -> (bool, bool) {
        let f = &self.part.features;
        let front = f[..i].iter().rev().find(|g| editable(g));
        let back = f[i + 1..].iter().find(|g| editable(g));
        (
            front.is_some_and(|g| g.d_back < f[i].d_front),
            back.is_some_and(|g| g.d_front > f[i].d_back),
        )
    }

    /// The threads the job's tools can cut on surface `i`.
    fn threads(&self, i: usize) -> Vec<MetricThread> {
        let measured = self.part.features.get(i).and_then(|f| f.measured);
        let cuts = |p: f64| {
            self.settings.tools.tools.iter().any(|t| match t.kind {
                ToolKind::Threading {
                    profile_angle_deg,
                    min_pitch,
                    max_pitch,
                    internal: false,
                    ..
                } => {
                    (profile_angle_deg - 60.0).abs() < 1e-6
                        && (min_pitch - 1e-9..=max_pitch + 1e-9).contains(&p)
                }
                _ => false,
            })
        };
        measured.map_or_else(Vec::new, |m| threads_for(m.cleans_up_at_mm, cuts))
    }

    /// Plans the changes with `e` among them; the surface is done with when that works.
    fn add(&mut self, e: Edit) -> Option<Option<Made>> {
        let done = self.plan(self.held?, self.with(e));
        if done.is_some() {
            self.form = None;
            self.selected = None;
        }
        done
    }

    /// Step 3 for something other than the size of surface `i`.
    fn form(&mut self, ui: &mut Ui, i: usize, mut form: Form) -> Option<Option<Made>> {
        let positive = |t: &str| number(t).filter(|v| *v > 0.0);
        // where the surface begins, negative behind the front face
        let front = self.part.features.get(i).map_or(0.0, |f| f.z_front);
        let sizes = match form {
            Form::Thread(_) => self.threads(i),
            _ => Vec::new(),
        };
        let (edit, (cut, back)) = match &mut form {
            Form::Groove(g) => {
                self.error_or(ui, "");
                ui.horizontal(|ui| {
                    field(ui, tr!("From the front"), &mut g.from, "", Keys::Number);
                    field(ui, tr!("Width"), &mut g.width, "", Keys::Number);
                    field(ui, tr!("Down to Ø"), &mut g.floor, "mm", Keys::Number);
                });
                let edit = number(&g.from)
                    .zip(positive(&g.width))
                    .zip(positive(&g.floor))
                    .map(|((from, width), diameter)| Edit::Groove {
                        z_front: -from,
                        z_back: -from - width,
                        diameter,
                    });
                let pressed = two(ui, tr!("Cut this groove"), edit.is_some(), tr!("Back"));
                (edit, pressed)
            }
            Form::Edge(e) => {
                self.error_or(ui, tr!("The back edge is the one towards the chuck."));
                ui.horizontal(|ui| {
                    for (end, label) in [
                        (End::Front, tr!("Front edge")),
                        (End::Back, tr!("Back edge")),
                    ] {
                        if choice(ui, label, e.end == end) {
                            e.end = end;
                        }
                    }
                    ui.add_space(space::S);
                    for (round, label) in [(false, tr!("Chamfer 45°")), (true, tr!("Radius"))] {
                        if choice(ui, label, e.round == round) {
                            e.round = round;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    field(ui, tr!("Size"), &mut e.size, "mm", Keys::Number);
                    let edit = positive(&e.size).map(|v| match e.round {
                        true => Edit::Round {
                            feature: i,
                            radius: v,
                            end: e.end,
                        },
                        false => Edit::Chamfer {
                            feature: i,
                            width: v,
                            end: e.end,
                        },
                    });
                    let pressed = two(ui, tr!("Cut this edge"), edit.is_some(), tr!("Back"));
                    (edit, pressed)
                })
                .inner
            }
            Form::Shoulder { off, length } => {
                self.error_or(
                    ui,
                    tr!("The face in front of this diameter moves towards the chuck. 0.1 mm cleans it."),
                );
                let before = (off.clone(), length.clone());
                ui.horizontal(|ui| {
                    field(ui, tr!("Take off"), off, "mm", Keys::Number);
                    let l = tr!("or length from the front");
                    field(ui, l, length, "mm", Keys::Number);
                });
                // the one typed last counts
                if *off != before.0 {
                    length.clear();
                } else if *length != before.1 {
                    off.clear();
                }
                let depth = positive(off)
                    .or_else(|| positive(length).map(|l| l + front))
                    .filter(|d| *d > 0.0);
                let edit = depth.map(|depth| Edit::Shoulder { feature: i, depth });
                let pressed = two(ui, tr!("Cut the shoulder"), edit.is_some(), tr!("Back"));
                (edit, pressed)
            }
            Form::Fillet(radius) => {
                self.error_or(
                    ui,
                    tr!("Left standing in the corner behind this diameter when it is turned smaller."),
                );
                ui.horizontal(|ui| {
                    field(ui, tr!("Radius"), radius, "mm", Keys::Number);
                    let edit = positive(radius).map(|radius| Edit::Fillet { feature: i, radius });
                    let pressed = two(ui, tr!("Leave this fillet"), edit.is_some(), tr!("Back"));
                    (edit, pressed)
                })
                .inner
            }
            Form::Face(depth) => {
                ui.label(tr!(
                    "The part gets shorter: the new front face is the program's zero."
                ));
                self.error_or(
                    ui,
                    tr!("Sizes and changes still count from the scanned face."),
                );
                ui.horizontal(|ui| {
                    field(ui, tr!("Take off"), depth, "mm", Keys::Number);
                    let edit = positive(depth).map(|depth| Edit::Face { depth });
                    let pressed = two(ui, tr!("Face it"), edit.is_some(), tr!("Back"));
                    (edit, pressed)
                })
                .inner
            }
            Form::Thread(t) => {
                self.error_or(
                    ui,
                    if sizes.is_empty() {
                        tr!("No thread of ISO 261 fits this diameter and the threading tools.")
                    } else {
                        tr!("Without a length, as far back as the tool gets.")
                    },
                );
                ui.horizontal(|ui| {
                    let l = muted(ui, tr!("Size"));
                    let chosen = t
                        .thread
                        .map_or(tr!("Choose it").into(), |t| t.designation());
                    egui::ComboBox::from_id_salt("scan-thread")
                        .selected_text(chosen)
                        .width(170.0)
                        .height(MENU)
                        .show_ui(ui, |ui| {
                            for m in &sizes {
                                let on = t.thread == Some(*m);
                                if ui.selectable_label(on, m.designation()).clicked() {
                                    t.thread = Some(*m);
                                }
                            }
                        })
                        .response
                        .labelled_by(l.id);
                    field(ui, tr!("Length"), &mut t.length, "mm", Keys::Number);
                });
                let length = match t.length.trim() {
                    "" => Some(None),
                    l => positive(l).map(Some),
                };
                let edit = t.thread.zip(length).map(|(thread, length)| Edit::Thread {
                    feature: i,
                    thread,
                    length,
                });
                let pressed = two(ui, tr!("Cut this thread"), edit.is_some(), tr!("Back"));
                (edit, pressed)
            }
        };
        if back {
            self.error = None;
            return None;
        }
        self.form = Some(form);
        if cut { self.add(edit?) } else { None }
    }

    fn select(&mut self, i: usize) {
        self.selected = Some(i);
        self.form = None;
        self.error = None;
        self.size = self
            .edits
            .iter()
            .find(|e| feature_of(e) == Some(i))
            .map_or_else(String::new, |e| match e {
                Edit::Diameter { diameter, .. } => mm(*diameter),
                Edit::Fit { fit, .. } => fit.to_string().replace('Ø', ""),
                _ => String::new(),
            });
    }

    /// The half section: metal, what is cut in red, the jaws, and where the scanner saw
    /// nothing. Each surface is a touch target over the full height of the part.
    fn drawing(&mut self, ui: &mut Ui, height: f32, enabled: bool) {
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        let th = intuicam_theme::current(ui.ctx()).view;
        let ink = design::palette(ui.ctx()).ink;
        let red = Role::Emergency.swatch(ui.ctx()).fill;
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, th.background.c());

        let held = self.held;
        // up to the end of the part, as soon as a bore can be seen there
        let typed = (self.hollow == Some(true)).then(|| self.length()).flatten();
        let back = held
            .map(|h| h.chuck_face_z - h.gripped_mm)
            .or(typed.map(|l| -l))
            .unwrap_or(self.part.z_back)
            .min(self.part.z_back);
        let top = self.part.contour.iter().map(|q| q.r).fold(1.0, f64::max);
        let area = Rect::from_min_max(
            rect.min + Vec2::new(16.0, 46.0),
            rect.max - Vec2::new(24.0, 24.0),
        );
        let k = (area.width() / -back as f32).min(area.height() / top as f32);
        let x = |z: f64| area.right() + (z as f32) * k;
        let y = |r: f64| area.bottom() - (r as f32) * k;

        // one mesh per area, so neighbouring pieces leave no seam
        let solid = |c: &[Zr], fill: Color32| {
            let mut m = egui::Mesh::default();
            for q in c {
                let n = m.vertices.len() as u32;
                m.colored_vertex(Pos2::new(x(q.z), y(0.0)), fill);
                m.colored_vertex(Pos2::new(x(q.z), y(q.r)), fill);
                if n > 0 {
                    m.add_triangle(n - 2, n - 1, n);
                    m.add_triangle(n - 1, n, n + 1);
                }
            }
            p.add(Shape::mesh(m));
        };
        let metal = th.stock.c();
        // the length in the jaws, not seen by the scanner
        if let Some(last) = self.part.contour.last()
            && back < last.z
        {
            solid(&[*last, Zr { z: back, r: last.r }], metal);
        }
        match &self.rework {
            Some(r) => {
                solid(&self.part.contour, red);
                solid(&r.contour, metal);
            }
            None => solid(&self.part.contour, metal),
        }
        let now = self
            .rework
            .as_ref()
            .map_or(&self.part.contour, |r| &r.contour);
        p.add(Shape::line(
            now.iter().map(|q| Pos2::new(x(q.z), y(q.r))).collect(),
            Stroke::new(1.5, th.section.c()),
        ));
        // the bore, as it was said to be
        let inside = self.inside();
        let hollow = inside.as_ref().map_or(&[][..], Inside::bores);
        for b in hollow {
            let end = b.z_back.unwrap_or(back).max(back);
            let r = Rect::from_min_max(
                Pos2::new(x(end), y(b.diameter / 2.0)),
                Pos2::new(x(b.z_front), y(0.0)),
            );
            p.rect_filled(r, 0.0, th.background.c());
        }
        for wall in bores::walls(hollow, back) {
            p.line_segment(
                wall.map(|(z, r)| Pos2::new(x(z), y(r))),
                Stroke::new(1.5, th.section.c()),
            );
        }
        let not_round = self.part.not_round.iter().map(|n| [n.z_front, n.z_back]);
        let marked = self.part.unknown.iter().map(|u| (*u, tr!("not seen")));
        for (u, why) in marked.chain(not_round.map(|n| (n, tr!("not round")))) {
            let r = Rect::from_min_max(Pos2::new(x(u[1]), y(top)), Pos2::new(x(u[0]), y(0.0)));
            p.rect_filled(
                r,
                0.0,
                Role::Abnormal.swatch(ui.ctx()).fill.gamma_multiply(0.5),
            );
            p.text(r.center(), Align2::CENTER_CENTER, why, text::small(), ink);
        }
        if let Some(h) = held {
            let r = self.part.radius_at(h.chuck_face_z);
            let jaw = Rect::from_min_max(
                Pos2::new(x(back), rect.top() + 8.0),
                Pos2::new(x(h.chuck_face_z), y(r)),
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
            &[
                Pos2::new(rect.left(), y(0.0)),
                Pos2::new(rect.right(), y(0.0)),
            ],
            Stroke::new(1.0, th.axis.c()),
            8.0,
            4.0,
        ));

        p.text(
            Pos2::new(x(0.0), y(0.0) + 3.0),
            Align2::RIGHT_TOP,
            tr!("front end"),
            text::small(),
            th.caption.c(),
        );

        // Touch targets, narrow surfaces last, so their sizes are placed around the others'.
        let mut order: Vec<usize> = (0..self.part.features.len()).collect();
        let width = |f: &ScannedFeature| f.z_front - f.z_back;
        order.sort_by(|a, b| {
            let (a, b) = (&self.part.features[*a], &self.part.features[*b]);
            (editable(a), width(b))
                .partial_cmp(&(editable(b), width(a)))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let across = touch_spans(
            &self
                .part
                .features
                .iter()
                .map(|f| (x(f.z_back), x(f.z_front), editable(f)))
                .collect::<Vec<_>>(),
        );
        let mut tapped = None;
        let mut labels: Vec<Rect> = Vec::new();
        for i in order {
            let f = &self.part.features[i];
            let (l, r) = (x(f.z_back), x(f.z_front));
            let (from, to) = across[i];
            let target =
                Rect::from_min_max(Pos2::new(from, rect.top()), Pos2::new(to, rect.bottom()))
                    .intersect(rect);
            let sense = if enabled && held.is_some() {
                Sense::click()
            } else {
                Sense::hover()
            };
            let resp = ui.interact(target, ui.scope_id().with(("surface", i)), sense);
            resp.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::Role::Button,
                    enabled && held.is_some(),
                    self.selected == Some(i),
                    name(f),
                )
            });
            if resp.clicked() {
                tapped = Some(i);
            }
            let on = self.selected == Some(i);
            if on || resp.hovered() {
                let line: Vec<Pos2> = vec![
                    Pos2::new(l, y(f.d_back / 2.0)),
                    Pos2::new(r, y(f.d_front / 2.0)),
                ];
                let c = if on { th.picked.c() } else { th.hovered.c() };
                p.add(Shape::line(line, Stroke::new(5.0, c)));
            }
            if editable(f) {
                let new = self
                    .edits
                    .iter()
                    .find(|e| feature_of(e) == Some(i))
                    .map(|e| match e {
                        Edit::Fit { fit, .. } => fit.to_string(),
                        Edit::Thread { thread, .. } => thread.designation(),
                        Edit::Diameter { diameter, .. } => format!("Ø{}", mm(*diameter)),
                        _ => String::new(),
                    });
                let changed = new.is_some();
                let what = new.unwrap_or_else(|| format!("Ø{:.2}", f.d_front));
                let galley = p.layout_no_wrap(what, text::small(), if changed { red } else { ink });
                let left = (l + r - galley.size().x) / 2.0;
                let over = [left - 3.0, left + galley.size().x + 3.0]
                    .map(|px| self.part.radius_at(f64::from((px - area.right()) / k)));
                let highest = over.into_iter().fold(f.d_front / 2.0, f64::max);
                let mut at = Rect::from_min_size(
                    Pos2::new(left, y(highest) - galley.size().y - 6.0),
                    galley.size(),
                );
                while labels.iter().any(|o| o.expand(3.0).intersects(at)) {
                    at = at.translate(Vec2::new(0.0, -galley.size().y - 2.0));
                }
                p.galley(at.min, galley, ink);
                labels.push(at);
                // the size written above a surface picks it too
                let id = ui.scope_id().with((tr!("size"), i));
                if ui.interact(at.expand(4.0), id, sense).clicked() {
                    tapped = Some(i);
                }
            }
        }
        if let Some(i) = tapped {
            self.select(i);
        }
        if self.part.simulated() {
            p.text(
                Pos2::new(rect.left() + 8.0, y(0.0) + 3.0),
                Align2::LEFT_TOP,
                tr!("Simulated scan, not a real part"),
                text::small(),
                ink,
            );
        }
    }
}

/// Where each surface takes a tap, along the part: `(left, right, can be changed)` on the
/// screen in, `(left, right)` out. A narrow one that can be changed is widened to the
/// touch size; where two then overlap, they meet halfway, so neither covers the other.
fn touch_spans(surfaces: &[(f32, f32, bool)]) -> Vec<(f32, f32)> {
    let mut spans: Vec<(f32, f32)> = surfaces
        .iter()
        .map(|&(l, r, change)| {
            let least = if change { design::TOUCH_MIN } else { 0.0 };
            let grow = ((least - (r - l)) / 2.0).max(0.0);
            (l - grow, r + grow)
        })
        .collect();
    let mut order: Vec<usize> = (0..surfaces.len()).filter(|&i| surfaces[i].2).collect();
    order.sort_by(|&a, &b| {
        let mid = |i: usize| surfaces[i].0 + surfaces[i].1;
        mid(a).total_cmp(&mid(b))
    });
    for w in order.windows(2) {
        let (a, b) = (w[0], w[1]);
        if spans[a].1 > spans[b].0 {
            let meet = (spans[a].1 + spans[b].0) / 2.0;
            spans[a].1 = meet;
            spans[b].0 = meet;
        }
    }
    spans
}

/// Whether a surface can be given a new size: a measured cylinder or groove.
fn editable(f: &ScannedFeature) -> bool {
    f.measured.is_some() && (f.d_front - f.d_back).abs() < 1e-9
}

/// A surface by its everyday name and size.
fn name(f: &ScannedFeature) -> String {
    let size = format!("Ø{:.3}", f.d_front);
    if editable(f) && f.depth > 0.0 {
        tr!("Groove {size}")
    } else if editable(f) {
        tr!("Diameter {size}")
    } else {
        crate::words::surface(f)
    }
}

/// An error of IntuiCAM in the language on the screen.
pub(crate) fn said(e: &impl ToString) -> String {
    say(&e.to_string()).into_owned()
}

/// IntuiCAM's message in the language on the screen, as a sentence.
pub(crate) fn sentence(e: &str) -> String {
    let e = say(e);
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

/// `error` in the colour of a caution; without one, `hint`.
pub(crate) fn error_note(ui: &mut Ui, error: Option<&str>, hint: &str) {
    match error {
        Some(e) => {
            design::marked(ui, Role::Abnormal, space::S, |ui, ink| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(e).font(text::small()).color(ink));
            });
        }
        None if hint.is_empty() => {}
        None => {
            muted(ui, hint);
        }
    }
}

pub(crate) fn muted(ui: &mut Ui, s: &str) -> egui::Response {
    ui.label(
        RichText::new(s)
            .font(text::small())
            .color(design::palette(ui.ctx()).ink_muted),
    )
}

/// A number field with its label. Its pad opens over the list of programs, so it stays
/// off the part and the run controls.
pub(crate) fn field(ui: &mut Ui, label: &str, value: &mut String, unit: &str, keys: Keys) {
    let l = muted(ui, label);
    // a name is as long as it likes, so it gets what is left of the row
    let width = if keys == Keys::Words {
        FIELD.max(ui.available_width())
    } else {
        FIELD
    };
    pad::field(ui, label, value, width, keys, Side::Left).labelled_by(l.id);
    if !unit.is_empty() {
        muted(ui, unit);
    }
}

pub(crate) fn button(ui: &mut Ui, label: &str, role: Role, width: f32, enabled: bool) -> bool {
    let (s, stroke) = design::button_look(ui.ctx(), role);
    let b = Button::new(RichText::new(label).font(text::body()).color(s.text))
        .fill(s.fill)
        .stroke(stroke)
        .min_size(egui::vec2(width, design::TOUCH_MIN));
    ui.add_enabled(enabled, b).clicked()
}

/// One of a few choices, marked when it is the one taken.
pub(crate) fn choice(ui: &mut Ui, label: &str, on: bool) -> bool {
    choice_of(ui, label, on, 96.0)
}

/// A [`choice`] at least `width` wide, for a row with many of them.
pub(crate) fn choice_of(ui: &mut Ui, label: &str, on: bool, width: f32) -> bool {
    let look = if on {
        design::selected(ui.ctx())
    } else {
        design::unselected(ui.ctx())
    };
    let b = Button::new(RichText::new(label).font(text::body()).color(look.text))
        .fill(look.fill)
        .min_size(egui::vec2(width, design::TOUCH_MIN));
    let r = ui.add(b);
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
    r.clicked()
}

pub(crate) fn action(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    button(
        ui,
        label,
        Role::Mandatory,
        ui.available_width() - space::S,
        enabled,
    )
}

/// The next step and, beside it, another choice (none: an empty label).
fn two(ui: &mut Ui, main: &str, enabled: bool, other: &str) -> (bool, bool) {
    if other.is_empty() {
        return (action(ui, main, enabled), false);
    }
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 2.0 * space::S) / 2.0;
        (
            button(ui, main, Role::Mandatory, w, enabled),
            button(ui, other, Role::Neutral, w, true),
        )
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: WCAG 2.2 success criterion 2.5.8 (target size, minimum): 24 px across, or
    // that much room around it. No outside reference for the split itself: a regression
    // test (issue #90, a groove covered the short diameter beside it on a small screen).
    #[test]
    fn neighbouring_surfaces_never_cover_each_other() {
        // on a 1280 × 720 panel: Ø30, Ø19.99, the groove, Ø20.01 and the chamfer
        let s = [
            (498.0, 729.0, true),
            (729.0, 760.0, true),
            (760.0, 776.0, true),
            (776.0, 880.0, true),
            (880.0, 884.0, false),
        ];
        let t = touch_spans(&s);
        for i in 0..3 {
            assert!(t[i].1 <= t[i + 1].0, "{t:?}");
        }
        for (i, (l, r)) in t.iter().take(4).enumerate() {
            assert!(r - l >= 24.0, "{i}: {l}..{r}");
            let mid = (s[i].0 + s[i].1) / 2.0;
            assert!(*l < mid && mid < *r, "{i}: {l}..{r} is not on its surface");
        }
        assert_eq!(t[4], (880.0, 884.0));
    }

    // Reference: ISO 261:1998 Table 2: Ø20 has the coarse pitch 2.5 and the fine ones 2, 1.5
    // and 1, Ø18 the same, Ø17 only 1.5 and 1. ISO 965-1: with position g the crest of M20
    // stays under 20 mm, so it fits a surface that cleans up at 19.99 mm.
    #[test]
    fn threads_offered_fit_the_surface_and_the_tool() {
        let names = |v: Vec<MetricThread>| -> Vec<String> {
            v.iter().map(MetricThread::designation).collect()
        };
        let all = names(threads_for(19.99, |_| true));
        assert_eq!(
            all[..8],
            [
                "M20-6g",
                "M20x2-6g",
                "M20x1.5-6g",
                "M20x1-6g",
                "M18-6g",
                "M18x2-6g",
                "M18x1.5-6g",
                "M18x1-6g"
            ]
        );
        let narrow = names(threads_for(19.99, |p| p <= 1.5));
        assert_eq!(narrow[..2], ["M20x1.5-6g", "M20x1-6g"]);
        assert!(
            !names(threads_for(19.7, |_| true))
                .iter()
                .any(|n| n.starts_with("M20"))
        );
    }

    // Reference: POSIX.1-2017 §4.16, seconds since the Epoch: 0 is 1970-01-01 00:00 UTC, and
    // 1234567890 is 2009-02-13 23:31:30 UTC. A leap day in a year divisible by 400.
    #[test]
    fn dates_are_those_of_the_civil_calendar() {
        assert_eq!(date(0), "1970-01-01 00:00 UTC");
        assert_eq!(date(1_234_567_890), "2009-02-13 23:31 UTC");
        assert_eq!(date(951_782_400), "2000-02-29 00:00 UTC");
        assert_eq!(date(951_868_800), "2000-03-01 00:00 UTC");
    }

    // Reference: ISO 286-1 notation of a toleranced size (nominal size, then the class,
    // "19 h6"); a plain number is a diameter in mm, with either decimal sign (ISO 80000-1
    // §7.3.2 allows both, clause **unverified**).
    #[test]
    fn sizes_are_read_as_people_write_them() {
        let d = |s: &str| match size_edit(1, s) {
            Some(Edit::Diameter { diameter, .. }) => Some(diameter),
            _ => None,
        };
        assert_eq!(d("19.6"), Some(19.6));
        assert_eq!(d(" Ø19,6 "), Some(19.6));
        for s in ["19 h6", "19h6", "Ø19 h6"] {
            assert!(
                matches!(size_edit(1, s), Some(Edit::Fit { ref fit, .. }) if fit.diameter() == 19.0),
                "{s}"
            );
        }
        assert!(size_edit(1, "").is_none() && size_edit(1, "thin").is_none());
    }
}
