//! What a program makes, at a glance in the list (issue #227): the outline its cuts leave, how
//! long it takes and of what material. Read beside the screen's thread, so that a long
//! program or a slow disk does not hold the screen.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::SystemTime;

use egui::{Color32, Rect, pos2, vec2};
use intuicam_job::Manifest;
use intuicam_nc::{Motion, MotionKind};
use intuigui_core::crash::{CENTRE, points};
use intuigui_core::intuicam::say;
use intuigui_viewer::backplot::read_program;
use intuigui_viewer::progress::{Plan, about};

use crate::program::is_program;
use crate::stick::beside;

/// Slices of the outline.
const SLICES: usize = 48;
/// Longer programs are not read for the list, bytes.
const LARGEST: u64 = 4 << 20;

/// What the list shows of a program.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Glance {
    /// Radius of each slice from the front end backwards, mm.
    pub outline: Vec<f32>,
    /// Length of the outline, mm.
    pub long: f32,
    /// Time and material.
    pub said: String,
}

impl Glance {
    /// Of the program `text` for `machine`, of `material` where its job file names one.
    pub fn of(text: &str, machine: Option<&str>, material: Option<&str>) -> Glance {
        let (outline, long) = outline(text).unwrap_or_default();
        let time = Plan::new(text, machine).map(|p| about(p.at(0).left_s));
        let material = material.map(|m| short(&say(m)).to_string());
        let said: Vec<String> = time.into_iter().chain(material).collect();
        Glance {
            outline,
            long,
            said: said.join("  ·  "),
        }
    }

    /// Draws the part, its front end on the right as on the lathe.
    pub fn draw(&self, painter: &egui::Painter, room: Rect, ink: Color32) {
        let widest = self.outline.iter().copied().fold(0.0, f32::max);
        if widest <= 0.0 || self.long <= 0.0 {
            return;
        }
        let scale = (room.width() / self.long).min(room.height() / (2.0 * widest));
        #[allow(clippy::cast_precision_loss)]
        let slice = self.long * scale / self.outline.len() as f32;
        let mut mesh = egui::Mesh::default();
        let mut right = room.center().x + 0.5 * self.long * scale;
        for r in &self.outline {
            let half = (r * scale).max(0.5);
            let slab = Rect::from_min_max(
                pos2(right - slice, room.center().y - half),
                pos2(right, room.center().y + half),
            );
            mesh.add_colored_rect(slab, ink);
            right -= slice;
        }
        // one mesh, so that no seams show between the slices
        painter.add(mesh);
    }
}

/// The grade alone where the name has one, `C45` of `Carbon steel C45 (1.0503), normalized`:
/// a row has no room for more.
fn short(material: &str) -> &str {
    let name = material.split(" (").next().unwrap_or(material);
    let digit = |w: &str| w.contains(|c: char| c.is_ascii_digit());
    name.split(' ').find(|w| digit(w)).unwrap_or(name)
}

/// Whether the step that IntuiCAM names so works inside the part or behind it: its cuts are
/// not the outline.
fn is_elsewhere(step: &str) -> bool {
    let c = step.to_ascii_lowercase();
    ["drill", "boring", "bore", "internal", "parting"]
        .iter()
        .any(|w| c.contains(w))
}

/// The length of the part in the header IntuiCAM writes, `(Bar D32. - part length 60. - …)`.
fn part_length(text: &str) -> Option<f64> {
    let line = text.lines().take(12).find(|l| l.starts_with("(Bar "))?;
    let (_, rest) = line.split_once("part length ")?;
    rest.split_whitespace().next()?.parse().ok()
}

/// The radius that the cuts leave in each slice, and the length.
fn outline(text: &str) -> Option<(Vec<f32>, f32)> {
    let program = read_program(text).ok()?;
    // the lines at which IntuiCAM's steps begin, and whether each cuts elsewhere
    let steps: Vec<(usize, bool)> = (1..)
        .zip(text.lines())
        .filter_map(|(n, l)| Some((n, is_elsewhere(crate::steps::name(l)?))))
        .collect();
    let elsewhere = |line: usize| {
        let step = steps.iter().rev().find(|(n, _)| *n <= line);
        step.is_some_and(|(_, e)| *e)
    };
    let shapes = |m: &&Motion| {
        let (dz, dr) = ((m.to.z - m.from.z).abs(), (m.to.r - m.from.r).abs());
        let cuts = matches!(m.kind, MotionKind::Linear { .. } | MotionKind::Arc { .. });
        // to the axis: faces the end, parts the part off or drills
        let ends = m.to.r.abs() <= CENTRE || dz >= dr && m.from.r.abs() <= CENTRE;
        cuts && !ends && !elsewhere(m.line)
    };
    let cut: Vec<_> = program
        .motions
        .iter()
        .filter(shapes)
        .flat_map(points)
        .collect();
    let back = cut.iter().map(|p| p.z).reduce(f64::min)?;
    let front = cut.iter().map(|p| p.z).reduce(f64::max)?;
    // the zero is on the front end; what is before it is the way in
    let front = if back < 0.0 { front.min(0.0) } else { front };
    let back = part_length(text).map_or(back, |l| back.max(-l));
    let long = front - back;
    if long <= 0.0 {
        return None;
    }
    let mut left = [f64::INFINITY; SLICES];
    for p in cut.iter().filter(|p| p.z <= front && p.z >= back) {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let i = ((front - p.z) / long * SLICES as f64) as usize;
        let slice = &mut left[i.min(SLICES - 1)];
        *slice = slice.min(p.r.abs());
    }
    // a slice no cut ended in is as its neighbour towards the front, or the first that is known
    let mut last = *left.iter().find(|r| r.is_finite())?;
    #[allow(clippy::cast_possible_truncation)]
    let radii = left
        .iter()
        .map(|r| {
            if r.is_finite() {
                last = *r;
            }
            last as f32
        })
        .collect();
    #[allow(clippy::cast_possible_truncation)]
    Some((radii, long as f32))
}

type Read = Vec<(PathBuf, Option<SystemTime>, Glance)>;

/// The glances of the files listed, read once for each version of a file.
#[derive(Default)]
pub struct Glances {
    machine: Option<String>,
    known: HashMap<PathBuf, (Option<SystemTime>, Glance)>,
    reading: Option<Receiver<Read>>,
    /// Files listed since the last reading began.
    listed: Option<Vec<PathBuf>>,
}

impl Glances {
    /// The machine whose speeds count.
    pub fn set_machine(&mut self, machine: Option<&str>) {
        if self.machine.as_deref() != machine {
            self.machine = machine.map(Into::into);
            let all = self.known.drain().map(|(p, _)| p).collect();
            self.listed.get_or_insert(all);
        }
    }

    /// These files are listed now.
    pub fn list(&mut self, files: &[PathBuf]) {
        self.listed = Some(files.iter().filter(|f| is_program(f)).cloned().collect());
    }

    /// Takes a file held in memory.
    pub fn take(&mut self, file: &Path, text: &str, material: Option<&str>) {
        if is_program(file) {
            let g = Glance::of(text, self.machine.as_deref(), material);
            self.known.insert(file.to_path_buf(), (None, g));
        }
    }

    /// Of `file`, once it is read.
    pub fn of(&self, file: &Path) -> Option<&Glance> {
        self.known.get(file).map(|(_, g)| g)
    }

    /// Takes what was read and has the rest read. `true` while something is being read.
    pub fn follow(&mut self) -> bool {
        match self.reading.as_ref().map(Receiver::try_recv) {
            Some(Err(TryRecvError::Empty)) => return true,
            Some(Ok(read)) => {
                self.reading = None;
                for (p, t, g) in read {
                    self.known.insert(p, (t, g));
                }
            }
            Some(Err(TryRecvError::Disconnected)) => self.reading = None,
            None => {}
        }
        let Some(files) = self.listed.take() else {
            return false;
        };
        let have: HashMap<PathBuf, Option<SystemTime>> = files
            .iter()
            .filter_map(|p| Some((p.clone(), self.known.get(p)?.0)))
            .collect();
        let machine = self.machine.clone();
        self.reading = Some(beside(move || read(files, &have, machine.as_deref())));
        true
    }
}

/// Reads the files whose version is not in `have`.
fn read(
    mut files: Vec<PathBuf>,
    have: &HashMap<PathBuf, Option<SystemTime>>,
    machine: Option<&str>,
) -> Read {
    let changed = |p: &Path| {
        let m = std::fs::metadata(p).ok()?;
        (m.len() <= LARGEST).then(|| m.modified().ok())?
    };
    files.retain(|p| have.get(p).is_none_or(|t| *t != changed(p)));
    let mut folder = None;
    let mut materials = HashMap::new();
    let mut out = Vec::new();
    for p in files {
        if folder.as_deref() != p.parent() {
            folder = p.parent().map(Path::to_path_buf);
            materials = folder.as_deref().map(materials_in).unwrap_or_default();
        }
        let time = changed(&p);
        let text = time.and_then(|_| std::fs::read_to_string(&p).ok());
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let material = materials.get(name).map(String::as_str);
        let glance = text.map(|t| Glance::of(&t, machine, material));
        out.push((p, time, glance.unwrap_or_default()));
    }
    out
}

/// The material of each program that a job file in `folder` names.
fn materials_in(folder: &Path) -> HashMap<String, String> {
    let paths = std::fs::read_dir(folder).into_iter().flatten();
    paths
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| crate::program::is_job_file(p))
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .flat_map(|t| materials(&t))
        .collect()
}

/// Each program that the job file `text` names, with the material.
pub fn materials(text: &str) -> Vec<(String, String)> {
    let Ok(m) = Manifest::from_json(text) else {
        return Vec::new();
    };
    let named = m.setups.iter();
    named
        .map(|s| (s.program.file.clone(), m.material.clone()))
        .collect()
}

/// Size of the picture in a row, px.
pub const PICTURE: egui::Vec2 = vec2(52.0, 36.0);

#[cfg(test)]
mod tests {
    use super::*;
    use intuicam_geom::lathe::Zr;

    const MODULATHE: Option<&str> = Some("ModuLathe v2");

    // Reference: the drawing of the part that the program was planned from
    // (`intuicam_cam::samples::collar_shaft_section`), away from its edges and the groove.
    #[test]
    fn the_outline_is_the_part() {
        let text = include_str!("../tests/programs/jobs/collar.ngc");
        let job = include_str!("../tests/programs/jobs/collar.intuijob");
        let materials = materials(job);
        assert_eq!(materials[0].0, "collar.ngc");
        let g = Glance::of(text, MODULATHE, Some(&materials[0].1));
        assert!(g.said.starts_with("about "), "{}", g.said);
        assert!(g.said.ends_with("  ·  C45"), "{}", g.said);
        assert!((g.long - 60.0).abs() < 1e-3, "{}", g.long);
        let at = |z: f32| g.outline[(z / g.long * g.outline.len() as f32) as usize];
        let drawn = intuicam_cam::samples::collar_shaft_section();
        for z in [10.0_f32, 28.0, 45.0, 59.0] {
            let over = |w: &&[Zr]| {
                w[0].z.min(w[1].z) < -f64::from(z) && w[0].z.max(w[1].z) > -f64::from(z)
            };
            let r = drawn.windows(2).filter(over).map(|w| w[0].r.max(w[1].r));
            let r = r.fold(0.0, f64::max);
            assert!((f64::from(at(z)) - r).abs() < 0.01, "Z -{z}: {} {r}", at(z));
        }
    }

    // No outside reference: what cannot be read has no picture, and a program that does not
    // move none either.
    #[test]
    fn nothing_is_made_up() {
        assert_eq!(Glance::of("M30\n", MODULATHE, None), Glance::default());
        assert_eq!(Glance::of("what is this", None, None), Glance::default());
    }
}
