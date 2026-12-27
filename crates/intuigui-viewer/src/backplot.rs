//! The toolpath of the picked program and the live tool trace (roadmap phase 2.3).
//!
//! The program is read with IntuiCAM's G-code reader (`intuicam-nc`), which IntuiCAM
//! compares motion for motion with LinuxCNC's own interpreter (`rs274`); IntuiGUI's
//! `backplot` test holds the moves drawn here against `rs274`'s canonical moves for the
//! same programs. The trace is the tool position from the controller's status
//! (`work_position`, the program's coordinates), so it lies on the drawn path.
//!
//! Drawn in the lathe's Z/X plane per ISO 841: Z to the right, X (a radius) up.

use std::sync::Arc;

use egui::{Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use intuicam_geom::lathe::Zr;
use intuicam_nc::{Dialect, Motion, MotionKind, NcProgram, Start};
use intuigui_protocol::{Axis, AxisValues, MachineStatus, ProgramState};
use intuigui_words::tr;

use crate::design::{self, Role};

/// Most points the trace keeps (at the 10 ms poll about 80 minutes of motion).
pub const TRACE_CAPACITY: usize = 500_000;

/// One recorded tool position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TracePoint {
    /// In the program's coordinates (z, radius), from the status's `work_position`.
    pub work: (f64, f64),
    /// In machine coordinates (z, radius), from the status's `machine_position`.
    pub machine: (f64, f64),
    /// Program line the controller reported with it.
    pub line: u32,
}

/// The work in the chuck while the program cuts it, in the program's coordinates.
#[derive(Debug, Clone, Default)]
pub struct Work {
    /// The work the program starts from, as triangles of the half above the axis.
    pub raw: Arc<Vec<[Zr; 3]>>,
    /// What is left of it now.
    pub left: Arc<Vec<[Zr; 3]>>,
    /// The outlines of what the program leaves in the end.
    pub finished: Arc<Vec<Vec<Zr>>>,
    /// `Z` of the jaws' face and the radius they hold.
    pub jaws: (f64, f64),
    /// What of the tool in use cuts, about the programmed point.
    pub tool: Vec<Zr>,
}

/// How long the jaws are drawn, and how far they stand out over the work, mm.
const JAWS: (f64, f64) = (14.0, 8.0);

/// The read program, the trace, and the view's pan and zoom.
pub struct Backplot {
    program: Result<NcProgram, String>,
    trace: Vec<TracePoint>,
    was_running: bool,
    centre: (f64, f64),
    scale: f64,
    fitted: bool,
    cuts_only: bool,
    work: Option<Work>,
}

/// `text` without its `;` comments. In LinuxCNC a `;` outside parentheses starts a
/// comment that runs to the end of the line (LinuxCNC documentation, "G-code overview",
/// section "Comments"); IntuiCAM's reader refuses them (IntuiCAM issue 348), so they
/// are taken out here, keeping every line in its place.
pub fn strip_semicolon_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let mut inside = false;
        let mut end = line.len();
        for (k, c) in line.char_indices() {
            match c {
                '(' => inside = true,
                ')' => inside = false,
                ';' if !inside => {
                    end = k;
                    break;
                }
                _ => {}
            }
        }
        out.push_str(&line[..end]);
    }
    out
}

/// Reads `text` as a LinuxCNC (RS274NGC) lathe program: as IntuiCAM writes them, or else as
/// one written by hand that sets every mode it needs.
///
/// # Errors
///
/// The line that is not understood, and why.
pub fn read_program(text: &str) -> Result<NcProgram, String> {
    if let Ok(p) = intuicam_nc::read(&strip_semicolon_comments(text), Dialect::LinuxCnc) {
        return Ok(p);
    }
    let by_hand = intuicam_nc::read_by_hand(text, &Start::default());
    by_hand.map(|p| p.program).map_err(|e| e.to_string())
}

fn axis(v: &AxisValues, a: Axis) -> Option<f64> {
    v.iter().find(|(x, _)| *x == a).map(|(_, v)| *v)
}

impl Backplot {
    /// Reads `text` as a LinuxCNC (RS274NGC) lathe program.
    pub fn read(text: &str) -> Backplot {
        Backplot {
            program: read_program(text),
            trace: Vec::new(),
            was_running: false,
            centre: (0.0, 0.0),
            scale: 1.0,
            fitted: false,
            cuts_only: false,
            work: None,
        }
    }

    /// Shows `program` in place of what was read, and keeps the trace and the view.
    pub fn show(&mut self, program: Result<NcProgram, String>) {
        self.program = program;
    }

    /// Leaves out the rapid moves and the trace, which cross the part's outline: the drawing is
    /// what the tools cut, and where the tool is.
    pub fn set_cuts_only(&mut self, cuts_only: bool) {
        let cuts_only = cuts_only && self.cutting_lines().is_some();
        self.fitted &= cuts_only == self.cuts_only;
        self.cuts_only = cuts_only;
    }

    /// Shows the work under the toolpath, or in its place where only the cuts are drawn.
    pub fn set_work(&mut self, work: Option<Work>) {
        self.fitted &= work.is_some() == self.work.is_some();
        self.work = work;
    }

    fn is_drawn(&self, m: &Motion) -> bool {
        !self.cuts_only || m.kind != MotionKind::Rapid
    }

    /// The motions read, or why the program could not be read.
    pub fn motions(&self) -> Result<&[Motion], &str> {
        match &self.program {
            Ok(p) => Ok(&p.motions),
            Err(e) => Err(e),
        }
    }

    /// The lines of the first cutting move and of the last move that goes anywhere, or
    /// `None` where the program cannot be read or does not cut.
    pub fn cutting_lines(&self) -> Option<(usize, usize)> {
        let m = self.motions().ok()?;
        let moves = |m: &&Motion| m.from != m.to;
        let first = m
            .iter()
            .filter(moves)
            .find(|m| m.kind != MotionKind::Rapid)?;
        Some((first.line, m.iter().rfind(moves)?.line))
    }

    /// The trace recorded since the last run started.
    pub fn trace(&self) -> &[TracePoint] {
        &self.trace
    }

    /// Records the tool position while this program runs. A new run clears the trace;
    /// the trace stays after the run ends.
    pub fn observe(&mut self, s: &MachineStatus) {
        let running = s.program_state != ProgramState::Idle;
        if running && !self.was_running {
            self.trace.clear();
        }
        self.was_running = running;
        if !running {
            return;
        }
        let (Some(wz), Some(wx), Some(mz), Some(mx)) = (
            axis(&s.work_position, Axis::Z),
            axis(&s.work_position, Axis::X),
            axis(&s.machine_position, Axis::Z),
            axis(&s.machine_position, Axis::X),
        ) else {
            return;
        };
        let p = TracePoint {
            work: (wz, wx),
            machine: (mz, mx),
            line: s.program_line,
        };
        if self
            .trace
            .last()
            .is_some_and(|l| l.work == p.work && l.line == p.line)
        {
            return;
        }
        if self.trace.len() >= TRACE_CAPACITY {
            self.trace.remove(0);
        }
        self.trace.push(p);
    }

    /// Points along a motion in (z, radius), arcs in steps of at most 3°.
    pub fn points(m: &Motion) -> Vec<(f64, f64)> {
        match m.kind {
            MotionKind::Arc {
                clockwise, centre, ..
            } => {
                let (cz, cr) = (centre.z, centre.r);
                let a0 = (m.from.r - cr).atan2(m.from.z - cz);
                let a1 = (m.to.r - cr).atan2(m.to.z - cz);
                let tau = std::f64::consts::TAU;
                // In the Z/X plane seen from +Y (ISO 841, G18), G2 runs clockwise: the
                // angle measured from +Z towards +X decreases.
                let mut sweep = if clockwise {
                    -((a0 - a1).rem_euclid(tau))
                } else {
                    (a1 - a0).rem_euclid(tau)
                };
                if sweep.abs() < 1e-12 {
                    sweep = if clockwise { -tau } else { tau };
                }
                let r = (m.from.z - cz).hypot(m.from.r - cr);
                let n = ((sweep.abs() / 3f64.to_radians()).ceil() as usize).max(1);
                (0..=n)
                    .map(|i| {
                        let a = a0 + sweep * i as f64 / n as f64;
                        (cz + r * a.cos(), cr + r * a.sin())
                    })
                    .collect()
            }
            _ => vec![(m.from.z, m.from.r), (m.to.z, m.to.r)],
        }
    }

    fn fit(&mut self, rect: Rect) {
        let mut lo = (f64::MAX, f64::MAX);
        let mut hi = (f64::MIN, f64::MIN);
        if let Ok(p) = &self.program {
            for m in p.motions.iter().filter(|m| self.is_drawn(m)) {
                for (z, r) in Self::points(m) {
                    lo = (lo.0.min(z), lo.1.min(r));
                    hi = (hi.0.max(z), hi.1.max(r));
                }
            }
        }
        if let Some(w) = &self.work {
            // the whole of it, on both sides of the axis, and room for the tool
            if self.cuts_only {
                (lo, hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
            }
            for p in w.raw.iter().flatten() {
                lo = (lo.0.min(p.z), lo.1.min(-p.r - JAWS.1));
                hi = (hi.0.max(p.z + 5.0), hi.1.max(p.r + JAWS.1));
            }
        }
        if lo.0 > hi.0 {
            lo = (-10.0, 0.0);
            hi = (10.0, 10.0);
        }
        // The spindle axis is always in view.
        lo.1 = lo.1.min(0.0);
        let (w, h) = ((hi.0 - lo.0).max(1.0), (hi.1 - lo.1).max(1.0));
        self.scale = (f64::from(rect.width()) / w).min(f64::from(rect.height()) / h) * 0.85;
        self.centre = ((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0);
        self.fitted = true;
    }

    fn draw_work(
        &self,
        painter: &egui::Painter,
        th: &intuicam_theme::ViewColors,
        w: &Work,
        at: &impl Fn(f64, f64) -> Pos2,
    ) {
        for (triangles, colour) in [(&w.raw, th.raw_stock.c()), (&w.left, th.stock.c())] {
            let mut mesh = egui::Mesh::default();
            // the half above the axis and the one below it
            for (t, side) in triangles.iter().flat_map(|t| [(t, 1.0), (t, -1.0)]) {
                let first = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
                for p in t {
                    mesh.colored_vertex(at(p.z, side * p.r), colour);
                }
                mesh.add_triangle(first, first + 1, first + 2);
            }
            painter.add(Shape::mesh(mesh));
        }
        for side in [1.0, -1.0] {
            for ring in w.finished.iter() {
                for edge in ring.windows(2) {
                    // an edge on the axis is inside the part, not on it
                    if edge.iter().any(|p| p.r > 1e-6) {
                        let ends = [edge[0], edge[1]].map(|p| at(p.z, side * p.r));
                        painter.line_segment(ends, Stroke::new(1.5, th.section.c()));
                    }
                }
            }
            let (face, r) = w.jaws;
            let jaw =
                Rect::from_two_pos(at(face - JAWS.0, side * r), at(face, side * (r + JAWS.1)));
            painter.rect_filled(jaw, 0.0, th.jaw.c());
        }
    }

    /// Draws the toolpath and the trace in the space left in `ui`. `line` is the
    /// controller's program line while this program is loaded (0: none).
    pub fn ui(&mut self, ui: &mut Ui, line: u32) {
        let size = ui.available_size().max(Vec2::splat(64.0));
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        if !self.fitted || resp.double_clicked() {
            self.fit(rect);
        }
        if resp.dragged() {
            let d = resp.drag_delta();
            self.centre.0 -= f64::from(d.x) / self.scale;
            self.centre.1 += f64::from(d.y) / self.scale;
        }
        if resp.hovered() {
            let s = ui.input(|i| i.smooth_scroll_delta.y + (i.zoom_delta() - 1.0) * 200.0);
            if s != 0.0 {
                self.scale = (self.scale * (1.0 + f64::from(s) * 0.002)).clamp(0.05, 2000.0);
            }
        }
        let th = intuicam_theme::current(ui.ctx()).view;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, th.background.c());
        let (c, k) = (self.centre, self.scale);
        let at = |z: f64, r: f64| -> Pos2 {
            Pos2::new(
                rect.center().x + ((z - c.0) * k) as f32,
                rect.center().y - ((r - c.1) * k) as f32,
            )
        };
        // The spindle axis (X = 0).
        let (z0, z1) = (
            c.0 - f64::from(rect.width()) / k,
            c.0 + f64::from(rect.width()) / k,
        );
        painter.add(Shape::dashed_line(
            &[at(z0, 0.0), at(z1, 0.0)],
            Stroke::new(1.0, th.axis.c()),
            8.0,
            4.0,
        ));
        let program = match &self.program {
            Ok(p) => p,
            Err(e) => {
                let ink = design::palette(ui.ctx()).ink;
                let why = painter.layout(
                    tr!("Cannot draw this program: {e}"),
                    crate::design::text::body(),
                    ink,
                    rect.width() - 24.0,
                );
                painter.galley(rect.left_top() + Vec2::new(12.0, 12.0), why, ink);
                return;
            }
        };
        let current = Role::Mandatory.swatch(ui.ctx()).fill;
        if let Some(w) = &self.work {
            self.draw_work(&painter, &th, w, &at);
        }
        // the part says it all to somebody who does not read toolpaths
        let paths = self.work.is_none() || !self.cuts_only;
        let motions = program.motions.iter().filter(|_| paths);
        for m in motions.filter(|m| self.is_drawn(m)) {
            let pts: Vec<Pos2> = Self::points(m).into_iter().map(|(z, r)| at(z, r)).collect();
            let rapid = matches!(m.kind, MotionKind::Rapid);
            let base = if rapid { th.rapid.c() } else { th.feed.c() };
            let line_no = m.line as u32;
            let (color, width) = if line > 0 && line_no == line {
                (current, 3.0)
            } else if line > 0 && line_no < line {
                (base.gamma_multiply(0.35), 1.5)
            } else {
                (base, 1.5)
            };
            if rapid {
                painter.add(Shape::dashed_line(
                    &pts,
                    Stroke::new(width, color),
                    6.0,
                    4.0,
                ));
            } else {
                painter.add(Shape::line(pts, Stroke::new(width, color)));
            }
        }
        if self.trace.len() > 1 && !self.cuts_only {
            let pts: Vec<Pos2> = self.trace.iter().map(|p| at(p.work.0, p.work.1)).collect();
            painter.add(Shape::line(
                pts,
                Stroke::new(1.5, design::palette(ui.ctx()).ink.gamma_multiply(0.8)),
            ));
        }
        if let Some(p) = self.trace.last() {
            let q = at(p.work.0, p.work.1);
            let tool = self.work.as_ref().map(|w| w.tool.as_slice());
            if let Some(tool) = tool.filter(|t| !t.is_empty()) {
                let outline = tool.iter().map(|t| at(p.work.0 + t.z, p.work.1 + t.r));
                let outline: Vec<Pos2> = outline.collect();
                let fill = th.insert.c().gamma_multiply(0.45);
                painter.add(Shape::convex_polygon(outline, fill, Stroke::NONE));
                let edge = tool.iter().map(|t| at(p.work.0 + t.z, p.work.1 + t.r));
                painter.add(Shape::closed_line(
                    edge.collect(),
                    Stroke::new(1.5, th.insert.c()),
                ));
            }
            painter.circle_stroke(q, 7.0, Stroke::new(2.5, current));
            painter.circle_filled(q, 2.5, current);
        }
        // Axis directions (ISO 841): +Z to the right, +X up.
        let o = rect.left_bottom() + Vec2::new(18.0, -18.0);
        let ink = th.caption.c();
        for (dir, name) in [(Vec2::new(36.0, 0.0), "Z"), (Vec2::new(0.0, -36.0), "X")] {
            painter.arrow(o, dir, Stroke::new(1.5, ink));
            painter.text(
                o + dir * 1.25,
                egui::Align2::CENTER_CENTER,
                name,
                crate::design::text::small(),
                ink,
            );
        }
    }
}
