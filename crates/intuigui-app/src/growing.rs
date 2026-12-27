//! The part growing out of the bar while its program runs (issue #226).
//!
//! IntuiCAM's job file says what the work looks like when the program finds it and what each
//! tool cuts with (IntuiCAM `docs/job-handoff.md`, `work_mm` and `outline_mm`). The program's
//! moves up to where the controller says the tool is take that material away, with IntuiCAM's
//! own simulation (`intuicam_nc::playback`). A program without a job file shows its toolpath.
//!
//! This is what the program cuts, not a measurement of the part.

use std::sync::Arc;

use geo::{LineString, MultiPolygon, Polygon};
use intuicam_geom::lathe::Zr;
use intuicam_job::{Outline, Tool};
use intuicam_nc::SegmentPath;
use intuicam_nc::playback::{Item, ItemKind, MaterialRun, Profile, Timeline, ToolShape};
use intuicam_tooling::MachineProfile;
use intuicam_view::lathe::triangulate;
use intuigui_core::job::JobCheck;
use intuigui_protocol::{Axis, MachineStatus, ProgramState};

use crate::backplot::{Work, read_program};

/// Moves no further than this from the tool than the nearest one are as near, mm: the first of
/// them counts, as the passes of a thread share their ends.
const AS_NEAR: f64 = 0.01;

/// The work in the chuck and how much of the program has cut it.
pub struct Growing {
    timeline: Timeline,
    material: MaterialRun,
    tools: Vec<Tool>,
    jaws: (f64, f64),
    /// The step of the timeline the tool is on.
    step: usize,
    /// How far the program is on its timeline, s.
    at_s: f64,
    was_running: bool,
    raw: Arc<Vec<[Zr; 3]>>,
    finished: Option<Arc<Vec<Vec<Zr>>>>,
    /// What was drawn last, and for which moment.
    drawn: Option<(f64, Work)>,
}

fn region(outlines: &[Outline]) -> MultiPolygon<f64> {
    let polygon = |o: &Outline| Polygon::new(LineString::from(o.clone()), Vec::new());
    MultiPolygon::new(outlines.iter().map(polygon).collect())
}

/// The point of `path` nearest to `p`: its distance and how far along it is, 0 to 1.
fn nearest(path: &SegmentPath, p: Zr) -> (f64, f64) {
    let far = |u: f64| path.point_at(u).distance(p);
    if let SegmentPath::Line { from, to } = *path {
        let d = to - from;
        let length = d.z * d.z + d.r * d.r;
        let along = (p.z - from.z) * d.z + (p.r - from.r) * d.r;
        let u = if length > 0.0 { along / length } else { 1.0 };
        let u = u.clamp(0.0, 1.0);
        return (far(u), u);
    }
    // an arc: the nearest of a few points, then closer and closer around it
    let mut width = 1.0 / 32.0;
    let mut best = (0..=32)
        .map(|i| f64::from(i) * width)
        .fold(0.0, |b, u| if far(u) < far(b) { u } else { b });
    while width > 1e-5 {
        width *= 0.5;
        for u in [best - width, best + width] {
            if (0.0..=1.0).contains(&u) && far(u) < far(best) {
                best = u;
            }
        }
    }
    (far(best), best)
}

/// When the tool is the share `u` of the way along `item`, s from the item's start: the
/// inverse of the rest-to-rest motion the timeline is made of.
fn time_along(item: &Item, u: f64) -> f64 {
    let whole = item.duration_s;
    let ItemKind::Move {
        distance_mm: length,
        profile: Profile::Trapezoid { v_peak, accel },
        ..
    } = item.kind
    else {
        return u * whole;
    };
    let ramp = (v_peak * v_peak / (2.0 * accel)).min(length / 2.0);
    let done = u * length;
    let t = if done <= ramp {
        (2.0 * done / accel).sqrt()
    } else if done >= length - ramp {
        whole - (2.0 * (length - done) / accel).sqrt()
    } else {
        (2.0 * ramp / accel).sqrt() + (done - ramp) / v_peak
    };
    if t.is_finite() {
        t.clamp(0.0, whole)
    } else {
        u * whole
    }
}

impl Growing {
    /// The work and the tools of the program `text`, if a job file clears it.
    /// `machine` is the controller's name of the lathe.
    pub fn new(check: &JobCheck, text: &str, machine: Option<&str>) -> Option<Growing> {
        let JobCheck::Clear {
            work,
            clamping,
            tools,
            ..
        } = check
        else {
            return None;
        };
        let program = read_program(text).ok()?;
        // the times decide nothing here, only the order of the moves
        let profile = [
            MachineProfile::intui_lathe(),
            MachineProfile::modulathe_v2(),
        ]
        .into_iter()
        .find(|p| Some(p.name.as_str()) == machine)
        .unwrap_or_else(MachineProfile::intui_lathe);
        let stock = region(work);
        let shape = |t: &Tool| ToolShape {
            number: t.number,
            outline: (t.outline_mm.iter()).map(|p| Zr::new(p[0], p[1])).collect(),
            offset: Zr::new(0.0, 0.0),
        };
        Some(Growing {
            timeline: Timeline::from_program(&program, &profile),
            raw: Arc::new(triangulate(&stock)),
            material: MaterialRun::new(stock, tools.iter().map(shape).collect()),
            tools: tools.clone(),
            jaws: (clamping.jaw_face_z_mm, clamping.diameter_mm / 2.0),
            step: 0,
            at_s: 0.0,
            was_running: false,
            finished: None,
            drawn: None,
        })
    }

    /// Another bar is in the chuck.
    pub fn begin_again(&mut self) {
        (self.step, self.at_s) = (0, 0.0);
    }

    /// Takes how far the program is, while the controller runs it. The part stays as it was
    /// cut when the program ends or is stopped, until it starts again.
    pub fn observe(&mut self, s: &MachineStatus) {
        let runs = s.program_state != ProgramState::Idle;
        if runs && !self.was_running {
            self.begin_again();
        }
        self.was_running = runs;
        let of = |a: Axis| s.work_position.iter().find(|(x, _)| *x == a).map(|v| v.1);
        if let (true, Some(z), Some(r)) = (runs, of(Axis::Z), of(Axis::X)) {
            self.follow(s.program_line as usize, Zr::new(z, r));
        }
    }

    /// The tool is at `tool` on `line`. Only later steps than the last one count: what is cut
    /// stays cut.
    fn follow(&mut self, line: usize, tool: Zr) {
        let items = &self.timeline.items;
        let of_line = items
            .iter()
            .enumerate()
            .skip(self.step)
            .skip_while(|(_, i)| i.line != line)
            .take_while(|(_, i)| i.line == line);
        let mut best: Option<(usize, f64, f64)> = None;
        for (k, item) in of_line {
            let ItemKind::Move { path, .. } = &item.kind else {
                continue;
            };
            let (far, u) = nearest(path, tool);
            if best.is_none_or(|(_, b, _)| far < b - AS_NEAR) {
                best = Some((k, far, u));
            }
        }
        if let Some((k, _, u)) = best {
            let t = items[k].start_s + time_along(&items[k], u);
            self.step = k;
            self.at_s = self.at_s.max(t);
        }
    }

    /// How much of the bar's section is left, mm².
    pub fn left_mm2(&mut self) -> f64 {
        use geo::Area;
        self.material.at(&self.timeline, self.at_s).unsigned_area()
    }

    /// The work as it is now, for the drawing.
    pub fn work(&mut self) -> Work {
        if let Some((at, work)) = &self.drawn
            && *at == self.at_s
        {
            return work.clone();
        }
        let finished = self.finished.get_or_insert_with(|| {
            let end = self.material.at(&self.timeline, self.timeline.total_s());
            let ring = |p: &Polygon<f64>| {
                let points = p.exterior().coords();
                points.map(|c| Zr::new(c.x, c.y)).collect()
            };
            Arc::new(end.iter().map(ring).collect())
        });
        let left = self.material.at(&self.timeline, self.at_s);
        let tool = self.timeline.pose_at(self.at_s).tool;
        let tool = tool.and_then(|n| self.tools.iter().find(|t| t.number == n));
        let work = Work {
            raw: self.raw.clone(),
            left: Arc::new(triangulate(&left)),
            finished: finished.clone(),
            jaws: self.jaws,
            tool: tool.map_or_else(Vec::new, |t| {
                let points = t.outline_mm.iter();
                points.map(|p| Zr::new(p[0], p[1])).collect()
            }),
        };
        self.drawn = Some((self.at_s, work.clone()));
        work
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use intuigui_backend_mock::{MockConfig, MockLathe};
    use intuigui_controller::Controller;
    use intuigui_core::job::check_program;

    fn collar() -> (Growing, Timeline) {
        let text = include_str!("../tests/programs/jobs/collar.ngc");
        let job = include_str!("../tests/programs/jobs/collar.intuijob");
        let jobs = [("collar.intuijob".to_string(), job.to_string())];
        let check = check_program("collar.ngc", text.as_bytes(), &jobs);
        let g = Growing::new(&check, text, Some("ModuLathe v2"));
        let g = g.unwrap_or_else(|| panic!("no work in {check:?}"));
        let t = g.timeline.clone();
        (g, t)
    }

    fn idle() -> MachineStatus {
        let mut lathe = MockLathe::new(MockConfig::modulathe_v2());
        lathe.status().unwrap_or_else(|e| panic!("{e}"))
    }

    fn at(line: usize, p: Zr) -> MachineStatus {
        MachineStatus {
            program_state: ProgramState::Running,
            program_line: u32::try_from(line).unwrap_or(0),
            work_position: vec![(Axis::X, p.r), (Axis::Z, p.z)],
            ..idle()
        }
    }

    // Reference: IntuiCAM's timeline of the program, whose times are held against LinuxCNC's
    // runs there. Line and position alone, which is all a controller says, have to lead to the
    // same moment, at a place in the middle of every move.
    #[test]
    fn line_and_position_say_how_far_the_program_is() {
        let (mut g, t) = collar();
        let mut seen = 0;
        for item in &t.items {
            let ItemKind::Move { distance_mm, .. } = item.kind else {
                continue;
            };
            if distance_mm < 0.05 {
                continue;
            }
            for share in [0.2, 0.5, 0.9] {
                let s = item.start_s + share * item.duration_s;
                g.observe(&at(item.line, t.pose_at(s).tool_at));
                assert!(
                    (g.at_s - s).abs() < 2e-3 * item.duration_s.max(1.0),
                    "line {}: {} for {s}",
                    item.line,
                    g.at_s
                );
                seen += 1;
            }
        }
        assert!(seen > 200, "{seen}");
    }

    // Reference: closed form. The bar is Ø32 and 81 mm long (`collar.intuijob`), so half its
    // section is 1296 mm². The finished collar shaft reaches Ø30 and starts at Z0: its bar is
    // 1 mm shorter then, and nowhere in front of the blade's cut is it still Ø32.
    #[test]
    fn the_bar_becomes_the_part() {
        let (mut g, t) = collar();
        assert!((g.left_mm2() - 1296.0).abs() < 1e-3);
        let mut last = f64::INFINITY;
        for s in (0..=20).map(|i| t.total_s() * f64::from(i) / 20.0) {
            let pose = t.pose_at(s);
            g.observe(&at(pose.line, pose.tool_at));
            let left = g.left_mm2();
            assert!(left <= last + 1e-6, "{left} after {last}");
            last = left;
        }
        let done = g.work();
        let points = || done.left.iter().flatten();
        let front = points().fold(f64::MIN, |z, p| z.max(p.z));
        assert!(front.abs() < 1e-3, "{front}");
        let thick = points()
            .filter(|p| p.z > -60.0)
            .fold(0.0, |r: f64, p| r.max(p.r));
        assert!((thick - 15.0).abs() < 0.05, "{thick}");
        // the end is kept until the next bar
        g.observe(&idle());
        assert!((g.left_mm2() - last).abs() < 1e-9);
        g.begin_again();
        assert!((g.left_mm2() - 1296.0).abs() < 1e-3);
    }
}
