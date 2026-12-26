//! Makes the program of the cycles page: every step of the list becomes operations of one
//! IntuiCAM plan, which IntuiCAM posts, reads back and simulates.
//!
//! The steps are worked through in order. A region of the bar's half section belongs to each,
//! which is what the operator asked to be taken away; what the regions leave is the part. The
//! paths are made from the material standing at that moment. The simulation then compares the
//! two, so a path that takes more than was asked shows up whatever the reason.
//!
//! Lathe conventions as in IntuiCAM: `(z, r)` in mm, `Z` along the spindle and `X` radial
//! (ISO 841), the zero on the finished front face, material at `z < 0`.

use geo::{BoundingRect, MultiPolygon};
use intuicam_cam::config::{ConfigSpace, polygon, rect};
use intuicam_cam::grid::GridOps;
use intuicam_cam::load::Load;
use intuicam_cam::ops::{self, CLEARANCE, CONTACT_CLEARANCE, RETRACT};
use intuicam_cam::overrides::{AP_RANGE, FEED_RANGE, VC_RANGE};
use intuicam_cam::plan::{clamping_check, simulation_findings, tool_changer_findings};
use intuicam_cam::shape::{cutting_outline, front_reach, tool_outline};
use intuicam_cam::stations::{shared_stations, tool_change_seconds, turret_findings};
use intuicam_cam::thread::{COMPOUND_DEG, RUN_IN_PITCHES, bar_clearance, cycle_for};
use intuicam_cam::workpiece::{Workpiece, mirror, mirror_path};
use intuicam_cam::{
    Finding, Operation, OperationKind, Plan, Spindle, ThreadCycle, Toolpath, axis_findings,
    slenderness_findings, workholding_findings,
};
use intuicam_geom::lathe::Zr;
use intuicam_job::Manifest;
use intuicam_post::{Dialect, PostOptions, post};
use intuicam_project::handoff;
use intuicam_tooling::thread::MetricThread;
use intuicam_tooling::workholding::SAFETY_FRICTION;
use intuicam_tooling::{
    CuttingData, CuttingRequest, MachineProfile, Material, OperationClass, Quality, Tool, ToolKind,
    ToolLibrary, recommend,
};
use intuigui_words::tr;

use crate::scan::{mm, sentence};

/// What the finishing pass of a turning or boring step takes off the radius, mm: the usual
/// allowance of the example in LinuxCNC's documentation of `G71` (its word `D`).
pub const FINISH: f64 = 0.2;

/// What that pass takes off a shoulder, mm. A planning choice, no standard.
const FINISH_SHOULDER: f64 = 0.1;

/// Corner radius IntuiCAM gives a parting blade, mm ([`tool_outline`]).
const BLADE_CORNER: f64 = 0.1;

/// How much higher than its deepest groove IntuiCAM draws a grooving blade, mm
/// ([`tool_outline`]).
const BLADE_HEAD: f64 = 5.0;

/// How much deeper than the root of a left-hand thread the groove goes that it starts in, mm
/// on the radius. A planning choice, no standard.
const RELIEF: f64 = 0.2;

/// The least an inside tool lifts off the wall on its way out, mm. A planning choice, no standard.
const LEAST_LIFT: f64 = 0.1;

/// Sizes closer than this are the same, mm: a tenth of the last digit written.
const SAME: f64 = 1e-4;

/// Material this thin is no material, mm: the rounding of regions that share an edge.
const SLIVER: f64 = 1e-6;

/// A drill deeper than three diameters clears its chips every one and a half: IntuiCAM's
/// rule, there a rule of thumb (**unverified**).
const PECK: (f64, f64) = (3.0, 1.5);

/// The bar and what it is held in.
#[derive(Debug, Clone)]
pub struct Setup {
    /// What the bar is made of.
    pub material: Material,
    /// The lathe.
    pub machine: MachineProfile,
    /// The tools that may be used.
    pub tools: ToolLibrary,
    /// Diameter of the bar.
    pub bar: f64,
    /// How far the bar stands out of the jaws, from their face to its end.
    pub out: f64,
    /// How far the bar's end stands in front of the zero.
    pub front: f64,
}

/// What a step does. Lengths and depths count from the zero towards the chuck.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// The front face, down to the zero.
    Face,
    /// The outside to a diameter, with a square shoulder.
    Turn {
        /// Finished diameter.
        diameter: f64,
        /// Where the shoulder stands.
        length: f64,
    },
    /// A hole to a diameter, with a square shoulder.
    Bore {
        /// Finished diameter.
        diameter: f64,
        /// Where the shoulder stands.
        depth: f64,
    },
    /// A 45° chamfer on the edge at `at`.
    Chamfer {
        /// On the edge of the hole.
        inside: bool,
        /// Its width along the axis, and as much across it.
        size: f64,
        /// Where the edge stands.
        at: f64,
    },
    /// A square groove.
    Groove {
        /// In the wall of the hole.
        inside: bool,
        /// Diameter of its floor.
        diameter: f64,
        /// Its wall towards the front.
        from: f64,
        /// Its width.
        width: f64,
    },
    /// A centre hole in the bar's end, as deep as its size asks for (ISO 6411 form A).
    Centre,
    /// A hole on the axis, as wide as the drill.
    Drill {
        /// Where the drill's tip stops.
        depth: f64,
    },
    /// A thread, from the front.
    Thread {
        /// Which one.
        thread: MetricThread,
        /// Where the full thread ends.
        length: f64,
    },
    /// The part off the bar.
    PartOff {
        /// Length of the part.
        length: f64,
    },
}

/// The numbers of a cut. In a [`Step`] an empty one is IntuiCAM's.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Numbers {
    /// Cutting speed, m/min.
    pub speed: Option<f64>,
    /// Feed, mm for each turn.
    pub feed: Option<f64>,
    /// Depth of cut, or how deep a drill goes before it clears its chips.
    pub depth: Option<f64>,
    /// Feed of the finishing pass.
    pub finish: Option<f64>,
}

/// One step of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// What it does.
    pub shape: Shape,
    /// Identifier of the tool in the set; `None` takes the one that suits best.
    pub tool: Option<String>,
    /// The numbers chosen.
    pub numbers: Numbers,
}

/// A change to the list that takes a problem away.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fix {
    /// Give step `step` this diameter.
    Diameter {
        /// The step, from 0.
        step: usize,
        /// The diameter it needs.
        diameter: f64,
    },
    /// Put a step in front of step `before`.
    Insert {
        /// The step, from 0.
        before: usize,
        /// What the new step does.
        shape: Shape,
    },
}

/// Why there is no program.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    /// The step it is about, from 0; `None` is the bar.
    pub step: Option<usize>,
    /// What is wrong, for the operator.
    pub text: String,
    /// What would help.
    pub fix: Option<Fix>,
}

/// What was made of a step.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Used {
    /// The tool taken.
    pub tool: String,
    /// The numbers IntuiCAM suggests for it.
    pub suggested: Numbers,
}

/// The program and all that belongs to it.
#[derive(Debug, Clone, Default)]
pub struct Made {
    /// The steps as IntuiCAM's plan, up to the first problem.
    pub plan: Option<Plan>,
    /// The step each operation of the plan belongs to.
    pub owner: Vec<usize>,
    /// What was made of each step, up to the first problem.
    pub used: Vec<Used>,
    /// Why there is no program.
    pub problem: Option<Problem>,
    /// What the check of the program read back found and must not be run.
    pub critical: Vec<String>,
    /// What else the operator should know.
    pub notes: Vec<String>,
    /// The program and its job file; empty when the program must not run.
    pub files: Vec<(String, String)>,
}

/// Name of the program file.
pub const PROGRAM: &str = "cycles.ngc";

type Region = MultiPolygon<f64>;

/// Why a step cannot be made, and what would help.
struct Stop(String, Option<Fix>);

impl From<String> for Stop {
    fn from(text: String) -> Stop {
        Stop(text, None)
    }
}

impl From<&str> for Stop {
    fn from(text: &str) -> Stop {
        Stop(text.into(), None)
    }
}

/// A length to be kept free, rounded up to 0.1 mm.
fn tenth(v: f64) -> String {
    mm((10.0 * v - 1e-6).ceil() / 10.0)
}

/// The narrowest hole and the largest outside radius of `m` between `z0` and `z1`.
fn extent(m: &Region, z0: f64, z1: f64) -> Option<(f64, f64)> {
    let band = rect(z0 + SLIVER, z1 - SLIVER, 0.0, 1e4);
    let b = m.intersection(&band).bounding_rect()?;
    Some((b.min().y, b.max().y))
}

/// `z` of the front of `m`.
fn front_of(m: &Region) -> f64 {
    m.bounding_rect().map_or(0.0, |b| b.max().x)
}

fn mirrored(outline: &[Zr]) -> Vec<Zr> {
    outline.iter().rev().map(|p| Zr::new(p.z, -p.r)).collect()
}

/// Whether the tool cuts a square shoulder on its way towards the chuck: a cutting edge
/// angle of 90° or more (`KAPR` of ISO 13399, from the holder's ISO 5608 style).
fn squares(tool: &Tool) -> bool {
    tool.geometry()
        .is_ok_and(|g| g.entering_angle_deg >= 90.0 - 1e-6 && g.entering_angle_deg <= 120.0)
}

/// Whether a tool can be chosen for `shape` at all.
pub fn suits(tool: &Tool, shape: &Shape) -> bool {
    match (&tool.kind, shape) {
        (ToolKind::Turning { internal, .. }, Shape::Face | Shape::Turn { .. }) => {
            !internal && squares(tool)
        }
        (ToolKind::Turning { internal, .. }, Shape::Bore { .. }) => *internal && squares(tool),
        (ToolKind::Turning { internal, .. }, Shape::Chamfer { inside, .. }) => {
            internal == inside && squares(tool)
        }
        (ToolKind::Grooving { internal, .. }, Shape::Groove { inside, .. }) => internal == inside,
        (ToolKind::Parting { .. }, Shape::Groove { inside: false, .. } | Shape::PartOff { .. })
        | (ToolKind::CentreDrill { .. }, Shape::Centre) => true,
        // a spotting drill makes no hole
        (kind @ ToolKind::Drill { .. }, Shape::Drill { .. }) => kind.hole_diameter().is_some(),
        (
            ToolKind::Threading {
                internal,
                min_pitch,
                max_pitch,
                profile_angle_deg,
                ..
            },
            Shape::Thread { thread, .. },
        ) => {
            *internal == thread.internal
                && (profile_angle_deg - 60.0).abs() < 1e-6
                && (min_pitch - 1e-9..=max_pitch + 1e-9).contains(&thread.pitch)
        }
        _ => false,
    }
}

/// Whether the set says which hole an inside grooving tool goes into. Others always say it.
pub fn hole_known(tool: &Tool) -> bool {
    !matches!(tool.kind, ToolKind::Grooving { internal: true, min_bore_diameter, .. }
        if min_bore_diameter <= 0.0)
}

/// How far an inside grooving tool goes into a hole that is narrower than its groove, mm: the
/// length of its neck, where the set says it.
fn neck(tool: &Tool) -> Option<f64> {
    match &tool.kind {
        ToolKind::Grooving {
            internal: true,
            body: Some(body),
            ..
        } => Some(body.l2),
        _ => None,
    }
}

/// Smallest hole the bar of an inside tool goes into, mm.
fn smallest_hole(tool: &Tool) -> f64 {
    match tool.kind {
        ToolKind::Turning {
            min_bore_diameter, ..
        }
        | ToolKind::Threading {
            min_bore_diameter, ..
        } => min_bore_diameter,
        ToolKind::Grooving {
            internal: true,
            min_bore_diameter,
            ..
        } if hole_known(tool) => min_bore_diameter,
        // at least the head as IntuiCAM draws it
        ToolKind::Grooving {
            internal: true,
            max_depth,
            ..
        } => max_depth + BLADE_HEAD,
        _ => 0.0,
    }
}

/// How far an inside tool lifts off the wall in a hole of `diameter`, mm: the usual distance,
/// or the room behind its bar. With the tip at the wall of the smallest hole the bar touches the
/// wall opposite, so in a wider one it has the difference of the two diameters. None where the
/// bar does not go in.
fn lift_in(tool: &Tool, diameter: f64) -> Option<f64> {
    let room = diameter - smallest_hole(tool);
    (room >= LEAST_LIFT - SAME).then(|| room.min(RETRACT))
}

/// Width and reach of a blade, mm.
fn blade(tool: &Tool) -> (f64, f64) {
    match tool.kind {
        ToolKind::Grooving {
            width, max_depth, ..
        }
        | ToolKind::Parting {
            width, max_depth, ..
        } => (width, max_depth),
        _ => (0.0, 0.0),
    }
}

/// What a step is made with.
struct Work<'a> {
    setup: &'a Setup,
    wp: &'a Workpiece,
    /// The material standing.
    standing: &'a Region,
    /// Where tools change.
    home: Zr,
    tool: &'a Tool,
    asked: Numbers,
}

/// The cut a step makes: its operations and the numbers suggested.
type Cut = (Vec<Operation>, Numbers);

impl Work<'_> {
    fn recommended(&self, class: OperationClass, diameter: f64) -> CuttingData {
        recommend(&CuttingRequest {
            class,
            material: &self.setup.material,
            tool: self.tool,
            machine: &self.setup.machine,
            quality: Quality::default(),
            diameter,
        })
    }

    /// An operation along `path`, with the way from the tool change to it and back.
    fn operation(
        &self,
        kind: OperationKind,
        cutting: CuttingData,
        spindle: Spindle,
        path: &Toolpath,
        reason: &str,
    ) -> Operation {
        let internal = self.tool.is_internal();
        let mut full = Toolpath::new(self.home);
        full.rapid(Zr::new(path.start.z, self.home.r));
        full.rapid(path.start);
        full.moves.extend(path.moves.iter().copied());
        if internal {
            // out of the hole before anything else
            full.rapid(Zr::new(path.start.z, full.end().r));
        }
        full.rapid(Zr::new(full.end().z, self.home.r));
        full.rapid(self.home);
        let outline = tool_outline(self.tool).unwrap_or_default();
        Operation {
            section: None,
            kind,
            tool_id: self.tool.id.clone(),
            tool_name: self.tool.name.clone(),
            tool_number: self.tool.number,
            internal,
            cutting,
            spindle,
            time_s: full.time_s(&spindle, self.setup.machine.rapid_rate),
            path: full,
            outline: if internal {
                mirrored(&outline)
            } else {
                outline
            },
            holder: if internal {
                Vec::new()
            } else {
                self.tool.holder_parts()
            },
            nose_radius: self.tool.nose_radius(),
            reason: reason.into(),
            thread: None,
            edited: self.asked != Numbers::default(),
            roughing: None,
            section: None,
            centre: Vec::new(),
            peak_cuts: Vec::new(),
        }
    }

    /// Whether the jaws hold these cuts with the safety factor VDI 3106 puts on friction.
    fn held(&self, operations: &[Operation]) -> bool {
        let s = self.setup;
        let spec = s.machine.chuck.workholding_or_default();
        let check = clamping_check(
            self.wp,
            &s.material,
            &s.machine,
            &s.tools,
            &spec,
            operations,
            s.bar,
        );
        check.slip.1.holding_ratio >= SAFETY_FRICTION
    }

    /// Lowers a suggestion until the jaws hold the cut, but not below `least`.
    fn gentle(&self, mut v: f64, least: f64, cut: impl Fn(f64) -> Vec<Operation>) -> f64 {
        while v > least && !self.held(&cut(v)) {
            v = (0.9 * v).max(least);
        }
        v
    }

    fn speed(c: CuttingData) -> Spindle {
        Spindle::ConstantSurfaceSpeed {
            vc: c.cutting_speed,
            max_rpm: c.max_rpm,
        }
    }

    fn face(&self) -> Result<Cut, Stop> {
        let front = front_of(self.standing);
        if front < SAME {
            return Err(tr!("The front already is at the zero, there is nothing to face.").into());
        }
        let (hole, radius) =
            extent(self.standing, 0.0, front).unwrap_or((0.0, self.wp.stock_radius));
        let reach = front_reach(&tool_outline(self.tool).unwrap_or_default());
        // a little past the axis, so that no pip stays; with a hole, a little into it
        let end = if hole > 0.5 { hole - 0.2 } else { -0.1 };
        let base = self.recommended(OperationClass::Facing, 2.0 * radius);
        let vc = self.asked.speed.unwrap_or(base.cutting_speed);
        let feed = self.asked.feed.unwrap_or(base.feed_per_rev);
        let at = |ap: f64| {
            let c = CuttingData {
                cutting_speed: vc,
                feed_per_rev: feed,
                depth_of_cut: ap.min(front),
                ..base
            };
            let path = ops::facing(&ops::levels(front, 0.0, ap), reach, radius, feed, end);
            let why = format!("front face, {} mm off", mm(front));
            vec![self.operation(OperationKind::Facing, c, Self::speed(c), &path, &why)]
        };
        let depth = self.gentle(base.depth_of_cut, 0.2, at);
        let suggested = Numbers {
            speed: Some(base.cutting_speed),
            feed: Some(base.feed_per_rev),
            depth: Some(depth),
            finish: None,
        };
        Ok((at(self.asked.depth.unwrap_or(depth)), suggested))
    }

    /// Turning and boring: passes along the axis in the pattern of LinuxCNC's `G71` cycle,
    /// then a finishing pass along the diameter and up the shoulder (`G70`). A hole is
    /// planned mirrored about the axis, where its wall is an outside.
    fn longitudinal(&self, diameter: f64, length: f64) -> Result<Cut, Stop> {
        let inside = self.tool.is_internal();
        let target = if inside {
            -diameter / 2.0
        } else {
            diameter / 2.0
        };
        let front = front_of(self.standing);
        let (hole, outside) = extent(self.standing, -length, front)
            .ok_or(tr!("There is no material at this place."))?;
        let from = if inside { -hole } else { outside };
        // room for the bar to lift off the wall on its way out
        let needs = smallest_hole(self.tool) + LEAST_LIFT;
        let room = lift_in(self.tool, 2.0 * hole);
        if inside && (hole < SAME || room.is_none()) {
            return Err(if hole < SAME {
                tr!(
                    "There is no hole down to {} mm yet. Drill one of at least Ø{} mm first; the \
                     drill's tip has to go deeper than the bore.",
                    mm(length),
                    mm(needs)
                )
            } else {
                tr!(
                    "This boring bar needs a hole of Ø{} mm to go in, the hole is Ø{} mm.",
                    mm(needs),
                    mm(2.0 * hole)
                )
            }
            .into());
        }
        if from - target < SAME {
            return Err(if inside {
                tr!("The hole already is Ø{} mm wide here.", mm(2.0 * hole))
            } else {
                tr!("The outside already is Ø{} mm here.", mm(2.0 * outside))
            }
            .into());
        }
        let (rough_kind, finish_kind) = if inside {
            (OperationKind::RoughBoring, OperationKind::FinishBoring)
        } else {
            (OperationKind::RoughTurning, OperationKind::FinishTurning)
        };
        let rn = self.tool.nose_radius();
        let widest = 2.0 * if inside { diameter / 2.0 } else { outside };
        let base = self.recommended(OperationClass::Roughing, widest);
        let fine = self.recommended(OperationClass::Finishing, diameter);
        let vc = self.asked.speed.unwrap_or(base.cutting_speed);
        let feed = self.asked.feed.unwrap_or(base.feed_per_rev);
        let slow = self.asked.finish.unwrap_or(fine.feed_per_rev);

        let start = front + rn + CLEARANCE;
        let wall = -length + rn;
        let lift = if inside {
            room.unwrap_or(0.0)
        } else {
            CLEARANCE
        };
        let off = lift.min(RETRACT);
        let top = from + rn + lift;
        let leave = target + FINISH;
        let real = |p: &Toolpath| if inside { mirror_path(p) } else { p.clone() };
        let what = format!(
            "{} Ø{} x {}",
            if inside { "bore" } else { "turn" },
            mm(diameter),
            mm(length)
        );
        let rough = |ap: f64| -> Vec<Operation> {
            let levels = ops::levels(from, leave, ap);
            if levels.is_empty() {
                return Vec::new();
            }
            let c = CuttingData {
                cutting_speed: vc,
                feed_per_rev: feed,
                depth_of_cut: (from - levels[0]).abs(),
                ..base
            };
            let end = wall + FINISH_SHOULDER;
            let mut p = Toolpath::new(Zr::new(start, top));
            for level in levels {
                let r = level + rn;
                p.rapid(Zr::new(start, r));
                p.feed(Zr::new(end, r), feed);
                p.feed(Zr::new(end + off, r + off), feed);
                p.rapid(Zr::new(start, r + off));
            }
            vec![self.operation(rough_kind, c, Self::speed(c), &real(&p), &what)]
        };
        let depth = self.gentle(base.depth_of_cut, 0.2, rough);
        let mut made = rough(self.asked.depth.unwrap_or(depth));

        // the material the finishing pass meets
        let swept: Vec<_> = made
            .iter()
            .map(|o| (o.outline.clone(), o.path.clone()))
            .collect();
        let left = intuicam_cam::simulate::remove(self.standing, &swept);
        let left = if inside { mirror(&left) } else { left };
        let c = CuttingData {
            cutting_speed: self.asked.speed.unwrap_or(fine.cutting_speed),
            feed_per_rev: slow,
            depth_of_cut: FINISH.min(from - target),
            ..fine
        };
        let mut p = Toolpath::new(Zr::new(start, top));
        p.rapid(Zr::new(start, target + rn));
        p.feed(Zr::new(wall, target + rn), slow);
        p.feed(Zr::new(wall, top), slow);
        p.rapid(Zr::new(start, top));
        // the shoulder is cut over its height at once: slower where the spindle or the jaws
        // would not stand that
        let edges = self
            .tool
            .geometry()
            .map(|g| cutting_outline(&g))
            .unwrap_or_default();
        let spec = self.setup.machine.chuck.workholding_or_default();
        let held = |peak: &intuicam_cam::load::PeakCut, _: f64| {
            let mut one = self.operation(finish_kind, c, Self::speed(c), &real(&p), "");
            one.path.moves.clear();
            one.peak_cuts = vec![*peak];
            let s = self.setup;
            let check = clamping_check(
                self.wp,
                &s.material,
                &s.machine,
                &s.tools,
                &spec,
                &[one],
                s.bar,
            );
            check.slip.1.holding_ratio >= SAFETY_FRICTION
        };
        let load = Load {
            edges: &edges,
            material: &self.setup.material,
            machine: &self.setup.machine,
            spindle: Self::speed(c),
            held: &held,
            lips: 1.0,
        };
        let p = load.limit(&p, &left);
        made.push(self.operation(
            finish_kind,
            c,
            Self::speed(c),
            &real(&p),
            &format!("{what}, last pass"),
        ));
        let suggested = Numbers {
            speed: Some(base.cutting_speed),
            feed: Some(base.feed_per_rev),
            depth: Some(depth),
            finish: Some(fine.feed_per_rev),
        };
        Ok((made, suggested))
    }

    /// A chamfer: the nose runs along the 45° line, `rε` beside it, in as many passes as the
    /// depth of cut asks for.
    fn chamfer(&self, inside: bool, size: f64, at: f64) -> Result<Cut, Stop> {
        let radius = self.edge(inside, size, at)?;
        // mirrored for a hole, whose wall then is an outside
        let r = if inside { -radius } else { radius };
        let rn = self.tool.nose_radius();
        let base = self.recommended(OperationClass::Finishing, 2.0 * radius);
        let rough = self.recommended(OperationClass::Roughing, 2.0 * radius);
        let vc = self.asked.speed.unwrap_or(base.cutting_speed);
        let feed = self.asked.feed.unwrap_or(base.feed_per_rev);
        let ap = self.asked.depth.unwrap_or(rough.depth_of_cut);
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let deep = size * half;
        let c = CuttingData {
            cutting_speed: vc,
            feed_per_rev: feed,
            depth_of_cut: ap.min(deep),
            ..base
        };
        // beyond each end of the line, so that the nose starts and ends in the air
        let before = rn + 0.5;
        let lift = if inside { RETRACT } else { CLEARANCE };
        let top = r + rn + lift;
        let mut p = Toolpath::new(Zr::new(-at + rn + before + CLEARANCE, top));
        for left in ops::levels(deep, 0.0, ap) {
            let off = left + rn + CONTACT_CLEARANCE;
            let line = |along: f64| {
                Zr::new(
                    -at - along * half + off * half,
                    r - size + along * half + off * half,
                )
            };
            let (a, b) = (line(-before), line(size / half + before));
            p.rapid(Zr::new(a.z + CLEARANCE, p.end().r));
            p.rapid(Zr::new(a.z + CLEARANCE, a.r));
            p.feed(a, feed);
            p.feed(b, feed);
            p.rapid(Zr::new(b.z, top.max(b.r)));
            p.rapid(Zr::new(-at + rn + before + CLEARANCE, top.max(b.r)));
        }
        let kind = if inside {
            OperationKind::FinishBoring
        } else {
            OperationKind::FinishTurning
        };
        let path = if inside { mirror_path(&p) } else { p };
        let why = format!("chamfer {} x 45 deg", mm(size));
        Ok((
            vec![self.operation(kind, c, Self::speed(c), &path, &why)],
            Numbers {
                speed: Some(base.cutting_speed),
                feed: Some(base.feed_per_rev),
                depth: Some(rough.depth_of_cut),
                finish: None,
            },
        ))
    }

    /// The radius of the edge at `at` on which a chamfer of `size` goes.
    fn edge(&self, inside: bool, size: f64, at: f64) -> Result<f64, Stop> {
        edge(self.standing, inside, size, at)
    }

    /// A square groove. One in a hole is planned mirrored about the axis, where the hole's
    /// wall is an outside; the blade goes in along the hole.
    fn groove(
        &self,
        inside: bool,
        diameter: f64,
        from: f64,
        width: f64,
        target: &Region,
    ) -> Result<Cut, Stop> {
        let (w, reach) = blade(self.tool);
        let (hole, outside) = extent(self.standing, -from - width, -from)
            .ok_or(tr!("There is no material at this place."))?;
        if w > width + SAME {
            return Err(tr!("The blade is {} mm wide, wider than the groove.", mm(w)).into());
        }
        let front = front_of(self.standing);
        let floor = diameter / 2.0;
        // the narrowest place of the hole on the way in
        let way = extent(self.standing, -from - width, front).map_or(hole, |e| e.0);
        let deep = if inside {
            let needs = smallest_hole(self.tool) + LEAST_LIFT;
            if way < SAME {
                return Err(tr!(
                    "There is no hole down to {} mm yet. Drill and bore it first.",
                    mm(from + width)
                )
                .into());
            }
            if lift_in(self.tool, 2.0 * way).is_none() {
                return Err(tr!(
                    "This tool needs a hole of Ø{} mm to go in, the hole is Ø{} mm.",
                    mm(needs),
                    mm(2.0 * way)
                )
                .into());
            }
            if floor - hole < SAME {
                return Err(tr!("The hole already is Ø{} mm wide here.", mm(2.0 * hole)).into());
            }
            if floor > outside - 0.2 {
                return Err(tr!("The groove would cut through to the outside.").into());
            }
            // the thicker bar behind the neck stays in front of what is narrower than the groove
            if let Some(neck) = neck(self.tool) {
                let behind = neck - from - width;
                let there = (behind < front - SAME)
                    .then(|| extent(self.standing, behind, front))
                    .flatten();
                if there.is_some_and(|e| e.0 < floor) {
                    return Err(tr!(
                        "This tool reaches {} mm into the hole, the groove ends at {} mm.",
                        mm(neck),
                        mm(front + from + width)
                    )
                    .into());
                }
            }
            floor - way
        } else {
            if outside - floor < SAME {
                return Err(tr!("The outside already is Ø{} mm here.", mm(2.0 * outside)).into());
            }
            if hole > floor - 0.2 {
                return Err(tr!("The groove would cut through to the hole.").into());
            }
            outside - floor
        };
        if deep > reach + SAME {
            return Err(tr!(
                "The groove is {} mm deep, this blade reaches {} mm.",
                mm(deep),
                mm(reach)
            )
            .into());
        }
        let outline = tool_outline(self.tool).unwrap_or_default();
        let corner = -outline.iter().map(|q| q.z).fold(0.0, f64::min);
        let cs = if inside {
            ConfigSpace::new(&mirror(target), &outline)
        } else {
            ConfigSpace::new(target, &outline)
        };
        let positions = ops::groove_positions(-from - width, -from, w, corner);
        let base = self.recommended(OperationClass::Grooving, 2.0 * outside.min(floor.max(hole)));
        let vc = self.asked.speed.unwrap_or(base.cutting_speed);
        let cut = |feed: f64| {
            let c = CuttingData {
                cutting_speed: vc,
                feed_per_rev: feed,
                ..base
            };
            let path = if inside {
                let lift = lift_in(self.tool, 2.0 * way).unwrap_or(0.0);
                let top = -way + corner + lift;
                let cuts = ops::plunges(&cs, &positions, top, feed);
                let mut p = Toolpath::new(Zr::new(front + corner + CLEARANCE, top));
                p.rapid(cuts.start);
                p.moves.extend(cuts.moves);
                p.rapid(p.start);
                mirror_path(&p)
            } else {
                ops::plunges(&cs, &positions, outside + corner + CLEARANCE, feed)
            };
            let side = if inside { "inside " } else { "" };
            let why = format!("{side}groove Ø{} x {}", mm(diameter), mm(width));
            vec![self.operation(OperationKind::Grooving, c, Self::speed(c), &path, &why)]
        };
        let feed = self.gentle(base.feed_per_rev, 0.02, cut);
        let suggested = Numbers {
            speed: Some(base.cutting_speed),
            feed: Some(feed),
            ..Numbers::default()
        };
        Ok((cut(self.asked.feed.unwrap_or(feed)), suggested))
    }

    /// A centre hole, for a drill to start in or for the tailstock's centre: one feed to the
    /// depth ISO 6411 gives with its size.
    fn centre(&self) -> Result<Cut, Stop> {
        let ToolKind::CentreDrill { hole, .. } = self.tool.kind else {
            return Err(tr!("This tool is no centre drill.").into());
        };
        let front = front_of(self.standing);
        let (open, outside) =
            extent(self.standing, front - 0.01, front).unwrap_or((0.0, self.wp.stock_radius));
        if open > SAME {
            return Err(tr!("There already is a hole in the middle.").into());
        }
        if hole.diameter / 2.0 > outside - 0.2 {
            return Err(tr!(
                "This centre hole is Ø{} mm wide, the bar's end is Ø{} mm.",
                mm(hole.diameter),
                mm(2.0 * outside)
            )
            .into());
        }
        let base = self.recommended(OperationClass::Drilling, hole.diameter);
        let vc = self.asked.speed.unwrap_or(base.cutting_speed);
        let rpm = self.setup.machine.rpm_for(vc, hole.diameter);
        let cut = |feed: f64| {
            let c = CuttingData {
                cutting_speed: vc,
                feed_per_rev: feed,
                ..base
            };
            let mut p = Toolpath::new(Zr::new(front + CLEARANCE, 0.0));
            p.feed(Zr::new(front - hole.depth, 0.0), feed);
            p.rapid(p.start);
            let why = format!("centre hole {}", hole.designation());
            let spindle = Spindle::Fixed { rpm };
            vec![self.operation(OperationKind::CentreDrilling, c, spindle, &p, &why)]
        };
        let feed = self.gentle(base.feed_per_rev, 0.02, cut);
        let suggested = Numbers {
            speed: Some(base.cutting_speed),
            feed: Some(feed),
            ..Numbers::default()
        };
        Ok((cut(self.asked.feed.unwrap_or(feed)), suggested))
    }

    fn drill(&self, depth: f64) -> Result<Cut, Stop> {
        let ToolKind::Drill {
            diameter,
            flute_length,
            ..
        } = self.tool.kind
        else {
            return Err(tr!("This tool is no drill.").into());
        };
        let front = front_of(self.standing);
        if depth + front > flute_length + SAME {
            return Err(tr!(
                "The hole is {} mm deep, this drill cuts {} mm.",
                mm(depth + front),
                mm(flute_length)
            )
            .into());
        }
        let hole = extent(self.standing, -depth, front).map_or(0.0, |e| e.0);
        if 2.0 * hole > diameter - SAME {
            return Err(tr!("There already is a hole of Ø{} mm here.", mm(2.0 * hole)).into());
        }
        let base = self.recommended(OperationClass::Drilling, diameter);
        let rpm = |vc: f64| self.setup.machine.rpm_for(vc, diameter);
        let peck = if depth + front > PECK.0 * diameter {
            PECK.1 * diameter
        } else {
            depth + front
        };
        let vc = self.asked.speed.unwrap_or(base.cutting_speed);
        let pecks = self.asked.depth.unwrap_or(peck);
        let free = ConfigSpace::from_obstacle(MultiPolygon(Vec::new()));
        let cut = |feed: f64| {
            let c = CuttingData {
                cutting_speed: vc,
                feed_per_rev: feed,
                ..base
            };
            let path = ops::drill(&free, front, -depth - 1.0, -depth, pecks, feed, true);
            let why = format!("drill Ø{} x {}", mm(diameter), mm(depth));
            let spindle = Spindle::Fixed { rpm: rpm(vc) };
            vec![self.operation(OperationKind::Drilling, c, spindle, &path, &why)]
        };
        let feed = self.gentle(base.feed_per_rev, 0.03, cut);
        let suggested = Numbers {
            speed: Some(base.cutting_speed),
            feed: Some(feed),
            depth: Some(peck),
            finish: None,
        };
        Ok((cut(self.asked.feed.unwrap_or(feed)), suggested))
    }

    /// The threading cycle and how far (mm) it reaches behind the end of the thread.
    ///
    /// The spindle turns forward (`M03`), which drives a right-hand screw into the bar (ISO
    /// 841), so a cut towards the chuck leaves a right-hand thread. A left-hand one is cut the
    /// other way with the same tool: it starts in a groove behind the thread and runs out over
    /// the bar's end.
    fn thread(&self, t: &MetricThread, length: f64) -> Result<(Cut, f64), Stop> {
        let rn = self.tool.nose_radius();
        let front = front_of(self.standing);
        let gap = bar_clearance(self.tool, t, length + front)
            .filter(|_| !t.internal || t.cut_diameters().0 > smallest_hole(self.tool) - SAME)
            .ok_or_else(|| {
                tr!(
                    "The bar of this tool does not fit into the hole of {}.",
                    t.designation()
                )
            })?;
        // the point programmed is the tool's tip, a nose radius from the middle of the nose, so
        // that `Z` of the `G76` line is the length asked for
        let run_in = RUN_IN_PITCHES * t.pitch;
        let (cycle, behind): (ThreadCycle, f64) = if t.left_hand {
            // how far along the thread the deepest pass starts after the first point, and the
            // half width of the insert at the crest
            let deep = t.depth();
            let along = deep * COMPOUND_DEG.to_radians().tan();
            let flank = (deep + rn) * 30f64.to_radians().tan() + rn;
            let start = -length - run_in - along - flank;
            let c = cycle_for(t, start, front + along + flank + CONTACT_CLEARANCE, rn, gap);
            let more = -length - start;
            // (for a shoulder behind the groove)
            let back = self.behind(&c, length + more) + rn;
            (c, more + back)
        } else {
            let c = cycle_for(t, front + run_in + rn, -length + rn, rn, gap);
            let behind = self.behind(&c, length);
            (c, behind)
        };
        let base = self.recommended(OperationClass::Threading, t.diameter);
        let vc = self.asked.speed.unwrap_or(base.cutting_speed);
        // the spindle turns no faster than the slide can follow with one pitch a turn
        let m = &self.setup.machine;
        let rpm = m.rpm_for(vc, t.diameter).min(m.max_feed_rate / t.pitch);
        let c = CuttingData {
            cutting_speed: std::f64::consts::PI * t.diameter * rpm / 1000.0,
            feed_per_rev: t.pitch,
            depth_of_cut: cycle.depths()[0],
            ..base
        };
        let why = format!("{} x {}", t.designation(), mm(length));
        let spindle = Spindle::Fixed { rpm };
        let path = if t.left_hand && t.internal {
            // in through the front, not through the wall
            let mut p = Toolpath::new(Zr::new(front + run_in + rn, cycle.drive_r));
            let cuts = cycle.path();
            p.rapid(cuts.start);
            p.moves.extend(cuts.moves);
            p
        } else {
            cycle.path()
        };
        let mut op = self.operation(OperationKind::Threading, c, spindle, &path, &why);
        op.thread = Some(cycle);
        let suggested = Numbers {
            speed: Some(base.cutting_speed),
            ..Numbers::default()
        };
        Ok(((vec![op], suggested), behind))
    }

    /// How far the threading tool reaches past the end of the thread: its insert's flank in
    /// the thread, and, where the part is higher (or the hole narrower) behind it, the insert
    /// and its holder up to that height.
    fn behind(&self, cycle: &ThreadCycle, length: f64) -> f64 {
        let inside = self.tool.is_internal();
        let rn = self.tool.nose_radius();
        let root = cycle.root_r();
        let mut parts = vec![tool_outline(self.tool).unwrap_or_default()];
        if inside {
            let bar = self.tool.boring_bar_parts(root + rn);
            parts.extend(bar.iter().map(|p| mirrored(p)));
        } else {
            parts.extend(self.tool.holder_parts());
        }
        let below = |height: f64| {
            let slab = rect(-1e3, 1e3, -1.0, height);
            parts
                .iter()
                .filter(|p| p.len() >= 3)
                .filter_map(|p| polygon(p).intersection(&slab).bounding_rect())
                .map(|b| -b.min().x)
                .fold(0.0, f64::max)
        };
        let widest = below(1e3);
        let there = extent(self.standing, -length - widest, -length);
        let height = there.map_or(
            0.0,
            |(hole, outside)| {
                if inside { root - hole } else { outside - root }
            },
        );
        below(height.max(cycle.depth)) - rn
    }

    fn part_off(&self, length: f64) -> Result<Cut, Stop> {
        let (w, reach) = blade(self.tool);
        let face = self.wp.chuck_face + self.wp.jaw_clearance;
        if -length - w < face - SAME {
            return Err(tr!(
                "The blade would come too near to the jaws: the bar has to stand out {} mm or \
                 more.",
                mm(length + w + self.wp.jaw_clearance + self.setup.front)
            )
            .into());
        }
        let (hole, outside) = extent(self.standing, -length - w, -length)
            .ok_or(tr!("There is no material at this place."))?;
        if outside - hole > reach + SAME {
            return Err(tr!(
                "The blade reaches {} mm and has {} mm to go. Turn the bar down to Ø{} mm there \
                 first, or take a longer blade.",
                mm(reach),
                mm(outside - hole),
                mm(2.0 * (reach + hole))
            )
            .into());
        }
        let end = if hole > 0.5 {
            hole - 0.5
        } else {
            -BLADE_CORNER - 0.2
        };
        let base = self.recommended(OperationClass::Parting, 2.0 * outside);
        let vc = self.asked.speed.unwrap_or(base.cutting_speed);
        let cut = |feed: f64| {
            let c = CuttingData {
                cutting_speed: vc,
                feed_per_rev: feed,
                ..base
            };
            let top = outside + BLADE_CORNER + CLEARANCE;
            let path = ops::part_off(-length, w, BLADE_CORNER, top, end, feed, 2.0);
            let why = format!("part off at {}", mm(length));
            vec![self.operation(OperationKind::PartingOff, c, Self::speed(c), &path, &why)]
        };
        let feed = self.gentle(base.feed_per_rev, 0.02, cut);
        let suggested = Numbers {
            speed: Some(base.cutting_speed),
            feed: Some(feed),
            ..Numbers::default()
        };
        Ok((cut(self.asked.feed.unwrap_or(feed)), suggested))
    }
}

/// The radius of the edge at `at` that a chamfer of `size` goes on.
fn edge(standing: &Region, inside: bool, size: f64, at: f64) -> Result<f64, Stop> {
    let pick = |e: (f64, f64)| if inside { e.0 } else { e.1 };
    let behind = extent(standing, -at - size, -at).map(pick);
    let ahead = extent(standing, -at, -at + 0.01).map(pick);
    let Some(r) = behind.filter(|r| *r > SAME) else {
        return Err(if inside {
            tr!("There is no hole here to chamfer.")
        } else {
            tr!("There is no material at this place.")
        }
        .into());
    };
    // what stands in front of the edge has to leave room for the chamfer
    let free = ahead.is_none_or(|a| {
        if inside {
            a >= r + size - SAME
        } else {
            a <= r - size + SAME
        }
    });
    if !free {
        return Err(
            if at.abs() < SAME && ahead.is_some_and(|a| (a - r).abs() < SAME) {
                tr!("The bar still stands in front of the zero. Face it first.")
            } else {
                tr!("There is no edge here with room for this chamfer.")
            }
            .into(),
        );
    }
    if !inside && size > r {
        return Err(tr!("The chamfer is larger than the part.").into());
    }
    Ok(r)
}

/// What the drill of `diameter` and `angle` takes away down to `depth`.
fn drilled(diameter: f64, angle: f64, depth: f64, front: f64) -> Region {
    let r = diameter / 2.0;
    let cone = r / (angle.to_radians() / 2.0).tan();
    let full = -depth + cone;
    let mut p = vec![Zr::new(-depth, 0.0)];
    if full < front + 1.0 {
        p.extend([
            Zr::new(front + 1.0, 0.0),
            Zr::new(front + 1.0, r),
            Zr::new(full, r),
        ]);
    }
    MultiPolygon(vec![polygon(&p)])
}

/// What a step takes away.
fn region(shape: &Shape, tool: &Tool, standing: &Region) -> Result<Region, Stop> {
    let front = front_of(standing).max(0.0) + 1.0;
    let far = 1e3;
    let one = |z0, z1, r0, r1| MultiPolygon(vec![rect(z0, z1, r0, r1)]);
    Ok(match *shape {
        Shape::Face => one(0.0, front, 0.0, far),
        Shape::Turn { diameter, length } => one(-length, front, diameter / 2.0, far),
        Shape::Bore { diameter, depth } => one(-depth, front, 0.0, diameter / 2.0),
        Shape::Chamfer { inside, size, at } => {
            let r = edge(standing, inside, size, at)?;
            let s = if inside { 1.0 } else { -1.0 };
            let mut p = vec![
                Zr::new(-at - size, r),
                Zr::new(-at, r + s * size),
                Zr::new(-at, r),
            ];
            if !inside {
                p.reverse();
            }
            MultiPolygon(vec![polygon(&p)])
        }
        Shape::Groove {
            inside,
            diameter,
            from,
            width,
        } => {
            let (r0, r1) = if inside {
                (0.0, diameter / 2.0)
            } else {
                (diameter / 2.0, far)
            };
            one(-from - width, -from, r0, r1)
        }
        Shape::Centre => match tool.kind {
            ToolKind::CentreDrill { hole, .. } => {
                let end = front_of(standing);
                let mut p = vec![Zr::new(end, 0.0)];
                p.extend(hole.wall().iter().map(|q| Zr::new(end + q.z, q.r)));
                MultiPolygon(vec![polygon(&p)])
            }
            _ => return Err(tr!("This tool is no centre drill.").into()),
        },
        Shape::Drill { depth } => match tool.kind {
            ToolKind::Drill {
                diameter,
                point_angle_deg,
                ..
            } => drilled(diameter, point_angle_deg, depth, front),
            _ => return Err(tr!("This tool is no drill.").into()),
        },
        Shape::Thread { .. } => MultiPolygon(Vec::new()),
        Shape::PartOff { length } => one(-1e4, -length, 0.0, far),
    })
}

/// Tolerance (mm) of the crest diameter of a class 6 thread: `Td(6) = 180·P^(2/3) −
/// 3.15/√P` µm outside; `TD1(6) = 433·P − 190·P^1.22` µm up to pitch 0.8 and `230·P^0.7`
/// above, inside.
///
/// Reference: the formulas ISO 965-1 gives for its tables of crest diameter tolerances
/// (clause **unverified**), as printed in Machinery's Handbook, metric screw threads.
pub fn crest_tolerance(t: &MetricThread) -> f64 {
    let p = t.pitch;
    let um = if !t.internal {
        180.0 * p.powf(2.0 / 3.0) - 3.15 / p.sqrt()
    } else if p < 0.9 {
        433.0 * p - 190.0 * p.powf(1.22)
    } else {
        230.0 * p.powf(0.7)
    };
    um / 1000.0
}

/// Whether the cylinder a thread goes on has the size it needs (ISO 965-1): outside from
/// `d + es` down, inside from `D1 + EI` up, each within its tolerance.
fn crest(
    standing: &Region,
    steps: &[Result<Step, String>],
    i: usize,
    t: &MetricThread,
    length: f64,
    behind: f64,
) -> Result<(), Stop> {
    let front = front_of(standing);
    let pick = |e: (f64, f64)| 2.0 * if t.internal { e.0 } else { e.1 };
    let now = extent(standing, -length, front).map_or(0.0, pick);
    let after = extent(standing, -length - behind, -length).map_or(now, pick);
    let (want, _) = t.cut_diameters();
    let tol = crest_tolerance(t);
    // sizes written to 1 µm
    let slack = 1e-3;
    let name = t.designation();
    // a left-hand thread brings a groove for the room behind it
    let shoulder = if t.left_hand { 0.0 } else { behind };
    let room = length + shoulder + 0.1;
    let set = |diameter: f64| -> Option<Fix> {
        let diameter = (diameter * 1000.0).round() / 1000.0;
        let near = |d: f64| (d - diameter).abs() < t.pitch;
        // the step that made this cylinder, when it was meant for the thread
        let made = steps[..i].iter().enumerate().rev().find_map(|(j, s)| {
            let s = s.as_ref().ok()?;
            match s.shape {
                Shape::Turn {
                    diameter: d,
                    length: l,
                } if !t.internal && l >= length + shoulder - SAME => Some((j, d)),
                Shape::Bore {
                    diameter: d,
                    depth: l,
                } if t.internal && l >= length + shoulder - SAME => Some((j, d)),
                _ => None,
            }
        });
        Some(match made.filter(|(_, d)| near(*d)) {
            Some((step, _)) => Fix::Diameter { step, diameter },
            None if t.internal => Fix::Insert {
                before: i,
                shape: Shape::Bore {
                    diameter,
                    depth: (10.0 * room).ceil() / 10.0,
                },
            },
            None => Fix::Insert {
                before: i,
                shape: Shape::Turn {
                    diameter,
                    length: (10.0 * room).ceil() / 10.0,
                },
            },
        })
    };
    if t.internal {
        if now < SAME {
            return Err(tr!("{name} needs a hole first, bored to Ø{} mm.", mm(want)).into());
        }
        if now < want - slack {
            return Err(Stop(
                tr!(
                    "The hole for {name} has to be Ø{} mm wide, it is Ø{} mm.",
                    mm(want),
                    mm(now)
                ),
                set(want),
            ));
        }
        if now > want + tol + slack {
            return Err(tr!(
                "The hole is too wide for {name}: Ø{} mm, at most Ø{} mm.",
                mm(now),
                mm(want + tol)
            )
            .into());
        }
        if t.left_hand {
            return start_groove(t, length, behind, i, after > t.cut_diameters().1);
        }
        if after < now - slack {
            return Err(tr!(
                "The tool needs {} mm behind the end of the thread. The hole has to be bored that \
                 much deeper.",
                tenth(behind)
            )
            .into());
        }
        return Ok(());
    }
    if now > want + slack {
        return Err(Stop(
            tr!(
                "The outside for {name} has to be Ø{} mm, it is Ø{} mm.",
                mm(want),
                mm(now)
            ),
            set(want),
        ));
    }
    if now < want - tol - slack {
        return Err(tr!(
            "The outside is too thin for {name}: Ø{} mm, at least Ø{} mm.",
            mm(now),
            mm(want - tol)
        )
        .into());
    }
    if t.left_hand {
        return start_groove(t, length, behind, i, after < t.cut_diameters().1);
    }
    if after > now + slack {
        return Err(tr!(
            "The tool needs {} mm behind the end of the thread to keep off the shoulder. Make the \
             thread shorter or the thinner part longer.",
            tenth(behind)
        )
        .into());
    }
    Ok(())
}

/// A left-hand thread needs a groove behind it, `free` when it is there, in which the
/// tool comes down and the slide gets up to its speed.
fn start_groove(
    t: &MetricThread,
    length: f64,
    behind: f64,
    before: usize,
    free: bool,
) -> Result<(), Stop> {
    if free {
        return Ok(());
    }
    let root = t.cut_diameters().1;
    let deeper = if t.internal {
        2.0 * RELIEF
    } else {
        -2.0 * RELIEF
    };
    let diameter = (10.0 * (root + deeper)).round() / 10.0;
    let width = (10.0 * behind).ceil() / 10.0;
    Err(Stop(
        tr!(
            "A left-hand thread is cut from the back to the front. It needs a groove behind it to \
             start in, Ø{} mm and {} mm wide.",
            mm(diameter),
            mm(width)
        ),
        Some(Fix::Insert {
            before,
            shape: Shape::Groove {
                inside: t.internal,
                diameter,
                from: length,
                width,
            },
        }),
    ))
}

/// The tool of the set that suits a step best.
fn best<'a>(setup: &'a Setup, shape: &Shape, standing: &Region) -> Option<&'a Tool> {
    let fitting = setup.tools.tools.iter().filter(|t| suits(t, shape));
    let front = front_of(standing);
    let hole = |depth: f64| extent(standing, -depth, front).map_or(0.0, |e| 2.0 * e.0);
    // of equally good ones the first in the set: `min_by` and the key say which is better
    let least =
        |key: &dyn Fn(&Tool) -> f64| fitting.clone().min_by(|a, b| key(a).total_cmp(&key(b)));
    // the strongest insert: the largest corner angle (`EPSR` of ISO 13399)
    let corner = |t: &Tool| t.geometry().map_or(0.0, |g| -g.included_angle_deg);
    // the thickest bar that goes in, or else the thinnest
    let bar = |t: &Tool, hole: f64, room: f64| {
        let needs = smallest_hole(t);
        if needs + room <= hole + SAME {
            -needs
        } else {
            1e3 + needs
        }
    };
    match *shape {
        Shape::Face | Shape::Turn { .. } => least(&corner),
        Shape::Chamfer {
            inside, size, at, ..
        } => {
            if inside {
                let h = hole(at + size);
                least(&|t| bar(t, h, 2.0 * RETRACT))
            } else {
                least(&corner)
            }
        }
        Shape::Bore { depth, .. } => {
            let h = hole(depth);
            least(&|t| bar(t, h, LEAST_LIFT))
        }
        Shape::Groove { width, .. } => least(&|t| {
            let (w, _) = blade(t);
            if w <= width + SAME { -w } else { 1e3 + w }
        }),
        Shape::PartOff { length } => {
            let need = extent(standing, -length - 1.0, -length).map_or(0.0, |e| e.1 - e.0);
            least(&|t| {
                let (w, reach) = blade(t);
                if reach >= need - SAME { w } else { 1e3 - reach }
            })
        }
        // the largest hole that leaves a rim: it guides a drill and carries a centre best
        Shape::Centre => {
            let end = extent(standing, front - 0.01, front).map_or(0.0, |e| 2.0 * e.1);
            least(&|t| match t.kind {
                ToolKind::CentreDrill { hole, .. } if hole.diameter + 1.0 <= end => -hole.diameter,
                ToolKind::CentreDrill { hole, .. } => 1e3 + hole.diameter,
                _ => f64::INFINITY,
            })
        }
        // a common size for a first hole, until the operator picks one
        Shape::Drill { .. } => least(&|t| match t.kind {
            ToolKind::Drill { diameter, .. } => (diameter - 10.0).abs(),
            _ => f64::INFINITY,
        }),
        Shape::Thread { thread, .. } => least(&|t| {
            if thread.internal {
                bar(t, thread.cut_diameters().0, 0.0)
            } else {
                0.0
            }
        }),
    }
}

/// Whether the numbers typed can be used at all.
fn usable(n: &Numbers) -> Result<(), String> {
    for (what, v, (lo, hi), unit) in [
        (tr!("The cutting speed"), n.speed, VC_RANGE, "m/min"),
        (tr!("The feed"), n.feed, FEED_RANGE, "mm"),
        (tr!("The depth"), n.depth, AP_RANGE, "mm"),
        (tr!("The finishing feed"), n.finish, FEED_RANGE, "mm"),
    ] {
        if v.is_some_and(|v| !(lo..=hi).contains(&v)) {
            return Err(tr!("{what} has to be between {lo} and {hi} {unit}."));
        }
    }
    Ok(())
}

/// Whether the sizes of a step make sense by themselves.
fn sound(shape: &Shape, setup: &Setup) -> Result<(), String> {
    let deepest = setup.out - setup.front - setup.machine.chuck.jaw_clearance;
    let (length, others): (f64, Vec<f64>) = match *shape {
        Shape::Face | Shape::Centre => return Ok(()),
        Shape::Turn { diameter, length } => (length, vec![diameter]),
        Shape::Bore { diameter, depth } => (depth, vec![diameter]),
        Shape::Chamfer { size, at, .. } => {
            if at < 0.0 {
                return Err(tr!("The edge cannot stand in front of the zero.").into());
            }
            (at + size, vec![size])
        }
        Shape::Groove {
            diameter,
            from,
            width,
            ..
        } => {
            if from < 0.0 {
                return Err(tr!("The groove cannot start in front of the zero.").into());
            }
            (from + width, vec![diameter, width])
        }
        Shape::Drill { depth } => (depth, vec![]),
        Shape::Thread { length, .. } | Shape::PartOff { length } => (length, vec![]),
    };
    if length <= 0.0 || others.iter().any(|v| *v <= 0.0) {
        return Err(tr!("Every size has to be more than 0.").into());
    }
    // a drill may go on inside the jaws' length, but not beyond their face
    if length > deepest + SAME {
        return Err(tr!(
            "This goes {} mm deep. With the bar standing out {} mm, {} mm is the most that \
             keeps clear of the jaws.",
            mm(length),
            mm(setup.out),
            mm(deepest.max(0.0))
        ));
    }
    Ok(())
}

/// Whether the bar can be held and turned.
fn holds(setup: &Setup) -> Result<(), String> {
    let m = &setup.machine;
    let c = &m.chuck;
    if setup.bar < c.min_grip_diameter || setup.bar > c.max_grip_diameter {
        return Err(tr!(
            "The chuck of this lathe holds bars from Ø{} to Ø{} mm.",
            mm(c.min_grip_diameter),
            mm(c.max_grip_diameter)
        ));
    }
    if setup.bar > m.max_turning_diameter {
        return Err(tr!(
            "This lathe turns bars up to Ø{} mm.",
            mm(m.max_turning_diameter)
        ));
    }
    if setup.out <= setup.front {
        return Err(tr!(
            "The bar has to stand out further than its end stands in front of the zero."
        )
        .into());
    }
    if setup.front < 0.0 {
        return Err(tr!("The zero cannot stand in front of the bar.").into());
    }
    if setup.out > m.max_turning_length {
        return Err(tr!(
            "The bar may stand out {} mm at most on this lathe.",
            mm(m.max_turning_length)
        ));
    }
    Ok(())
}

/// The bar in the chuck, before anything is cut.
fn workpiece(setup: &Setup) -> Workpiece {
    let radius = setup.bar / 2.0;
    let chuck_face = setup.front - setup.out;
    let mut wp = Workpiece {
        section: Vec::new(),
        length: -chuck_face,
        stock_radius: radius,
        stock_front: setup.front,
        chuck_face,
        parting_width: 0.0,
        back_face_allowance: 0.0,
        back_relief: 0.0,
        back_radius: radius,
        back_bore_radius: 0.0,
        front_bore_radius: 0.0,
        front_outer_radius: radius,
        grip_length: setup.machine.chuck.grip_length,
        stock_inner_radius: 0.0,
        initial_stock: None,
        chuck: Vec::new(),
        jaw_clearance: 0.0,
        centre_hole: None,
    };
    wp.place_chuck(&setup.machine.chuck);
    wp
}

/// Makes the program for `steps`. A step that cannot be read yet brings its reason along.
pub fn make(setup: &Setup, steps: &[Result<Step, String>]) -> Made {
    let mut made = Made::default();
    if let Err(text) = holds(setup) {
        made.problem = Some(Problem {
            step: None,
            text,
            fix: None,
        });
        return made;
    }
    let mut wp = workpiece(setup);
    let home = Zr::new(wp.stock_front + 10.0, wp.stock_radius + 10.0);
    // in front of the jaws
    let mut standing: Region = MultiPolygon(vec![rect(
        wp.chuck_face,
        wp.stock_front,
        0.0,
        wp.stock_radius,
    )]);
    let mut operations: Vec<Operation> = Vec::new();
    let mut thread_zones: Vec<[f64; 4]> = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let one = step
            .as_ref()
            .map_err(|e| Stop(e.clone(), None))
            .and_then(|s| {
                if wp.parting_width > 0.0 {
                    return Err(tr!("The part is off already. Move parting off to the end.").into());
                }
                one_step(setup, steps, i, s, &wp, &standing, home)
            });
        match one {
            Ok(done) => {
                standing = done.standing;
                made.used.push(done.used);
                made.owner.extend(done.operations.iter().map(|_| i));
                operations.extend(done.operations);
                thread_zones.extend(done.zone);
                if let Some((length, width)) = done.parted {
                    wp.length = length;
                    wp.parting_width = width;
                }
            }
            Err(Stop(text, fix)) => {
                made.problem = Some(Problem {
                    step: Some(i),
                    text,
                    fix,
                });
                break;
            }
        }
    }
    let part = standing.0.iter().max_by(|a, b| {
        use geo::Area;
        a.unsigned_area().total_cmp(&b.unsigned_area())
    });
    wp.section = part.map_or_else(Vec::new, |p| {
        let ring = p.exterior();
        let n = ring.0.len().saturating_sub(1);
        ring.0[..n].iter().map(|c| Zr::new(c.x, c.y)).collect()
    });
    if operations.is_empty() {
        if made.problem.is_none() {
            made.problem = Some(Problem {
                step: None,
                text: tr!("Add a step.").into(),
                fix: None,
            });
        }
        made.plan = Some(plan_of(setup, wp, Vec::new(), home, thread_zones));
        return made;
    }
    let plan = plan_of(setup, wp, operations, home, thread_zones);
    if made.problem.is_none() {
        finish(setup, &plan, &mut made);
    }
    made.plan = Some(plan);
    made
}

/// What a step did.
struct Done {
    operations: Vec<Operation>,
    used: Used,
    standing: Region,
    /// The box a thread cuts into, `[z0, z1, r0, r1]`.
    zone: Option<[f64; 4]>,
    /// Length of the part cut off and the width of the cut.
    parted: Option<(f64, f64)>,
}

fn one_step(
    setup: &Setup,
    steps: &[Result<Step, String>],
    i: usize,
    s: &Step,
    wp: &Workpiece,
    standing: &Region,
    home: Zr,
) -> Result<Done, Stop> {
    sound(&s.shape, setup)?;
    usable(&s.numbers)?;
    let tool = match &s.tool {
        Some(id) => setup.tools.get(id).filter(|t| suits(t, &s.shape)),
        None => best(setup, &s.shape, standing),
    };
    let tool = tool.ok_or_else(|| match &s.shape {
        _ if let Some(id) = &s.tool => match setup.tools.get(id) {
            Some(_) => {
                tr!("The tool chosen for this step cannot do it. Choose another.").to_string()
            }
            None => tr!("The tool chosen for this step is not in the machine. Choose another.")
                .to_string(),
        },
        Shape::Thread { thread, .. } => tr!(
            "No tool of this set cuts {}, pitch {} mm.",
            thread.designation(),
            mm(thread.pitch)
        ),
        Shape::Groove { inside: true, .. } => {
            tr!("None of these tools cuts grooves in a hole.").to_string()
        }
        Shape::Centre => tr!("There is no centre drill among these tools.").to_string(),
        _ => tr!("No tool of this set can do this.").to_string(),
    })?;
    let work = Work {
        setup,
        wp,
        standing,
        home,
        tool,
        asked: s.numbers,
    };
    let gone = region(&s.shape, tool, standing)?;
    let after = standing.difference(&gone);
    let (mut zone, mut parted) = (None, None);
    let (operations, suggested) = match s.shape {
        Shape::Face => work.face()?,
        Shape::Turn { diameter, length } => work.longitudinal(diameter, length)?,
        Shape::Bore { diameter, depth } => {
            let outside = extent(standing, -depth, front_of(standing)).map_or(0.0, |e| e.1);
            if diameter / 2.0 > outside - 0.2 {
                return Err(tr!("The bore leaves no wall.").into());
            }
            work.longitudinal(diameter, depth)?
        }
        Shape::Chamfer { inside, size, at } => {
            if inside
                && 2.0 * work.edge(true, size, at)? < smallest_hole(tool) + 2.0 * RETRACT - SAME
            {
                return Err(tr!(
                    "This boring bar needs a hole of Ø{} mm to go in.",
                    mm(smallest_hole(tool) + 2.0 * RETRACT)
                )
                .into());
            }
            work.chamfer(inside, size, at)?
        }
        Shape::Groove {
            inside,
            diameter,
            from,
            width,
        } => work.groove(inside, diameter, from, width, &after)?,
        Shape::Centre => work.centre()?,
        Shape::Drill { depth } => {
            let diameter = match tool.kind {
                ToolKind::Drill { diameter, .. } => diameter,
                _ => 0.0,
            };
            let thin = extent(standing, -depth, front_of(standing)).map_or(0.0, |e| e.1);
            if diameter / 2.0 > thin - 0.2 {
                return Err(tr!("The drill is as wide as the part.").into());
            }
            work.drill(depth)?
        }
        Shape::Thread { thread, length } => {
            let (cut, behind) = work.thread(&thread, length)?;
            crest(standing, steps, i, &thread, length, behind)?;
            let (a, b) = thread.cut_diameters();
            // the insert's nose is rounder than the thread's root and goes a little past it
            let deep = 0.05;
            let (r0, r1) = if thread.internal {
                (a / 2.0 - 0.01, b / 2.0 + deep)
            } else {
                (b / 2.0 - deep, a / 2.0 + 0.01)
            };
            zone = Some([-length - behind - 0.01, front_of(standing) + 0.01, r0, r1]);
            cut
        }
        Shape::PartOff { length } => {
            let cut = work.part_off(length)?;
            parted = Some((length, blade(tool).0));
            cut
        }
    };
    Ok(Done {
        operations,
        used: Used {
            tool: tool.id.clone(),
            suggested,
        },
        standing: after,
        zone,
        parted,
    })
}

/// The plan of `operations`, simulated.
fn plan_of(
    setup: &Setup,
    workpiece: Workpiece,
    operations: Vec<Operation>,
    tool_change: Zr,
    thread_zones: Vec<[f64; 4]>,
) -> Plan {
    let s = setup;
    let time = operations.iter().map(|o| o.time_s).sum::<f64>()
        + if operations.is_empty() {
            0.0
        } else {
            tool_change_seconds(&operations, &s.tools, &s.machine, tool_change.r)
        };
    // tools of one station: the program stops to change them by hand
    let by_hand = shared_stations(&operations, &s.tools, &s.machine);
    let mut plan = Plan {
        workpiece,
        operations,
        tool_change,
        verification: intuicam_cam::simulate::Verification {
            gouge_area: 0.0,
            gouge_depth: 0.0,
            rapid_collision_area: 0.0,
            rapid_collision_depth: 0.0,
            leftover_area: 0.0,
            leftover_depth: 0.0,
            holder_collision_area: 0.0,
            holder_collision_depth: 0.0,
            fixture_collision_area: 0.0,
            fixture_collision_depth: 0.0,
        },
        cycle_time_s: time,
        thread_zones,
        warnings: Vec::new(),
        drilled_bores: Vec::new(),
        partial_parting: None,
        threads_without_tool: Vec::new(),
        bore_unmade: false,
        uncut_grooves: Vec::new(),
        groove_allowances: Vec::new(),
        drill_allowances: Vec::new(),
        shared_stations: by_hand,
        left_by_setup_before: Vec::new(),
        tailstock: None,
        missing_tool: None,
    };
    if plan.operations.is_empty() {
        return plan;
    }
    plan.verification = plan.simulate(&plan.cuts());
    let ops = &plan.operations;
    let mut w = simulation_findings(&plan.verification, "the toolpaths");
    w.extend(axis_findings(ops));
    w.extend(tool_changer_findings(
        ops,
        &s.machine.tool_changer,
        &plan.shared_stations,
    ));
    if s.machine.tool_changer.is_turret() {
        w.extend(turret_findings(ops, &s.tools, &s.machine, &plan.workpiece));
    }
    let spec = s.machine.chuck.workholding_or_default();
    let grip = clamping_check(
        &plan.workpiece,
        &s.material,
        &s.machine,
        &s.tools,
        &spec,
        ops,
        s.bar,
    );
    w.extend(workholding_findings(&plan.workpiece, &spec, &grip));
    w.extend(slenderness_findings(
        &plan.workpiece,
        &s.material,
        &Quality::default(),
        &[],
        ops,
    ));
    plan.warnings = w;
    plan
}

/// Posts the plan, reads the program back, simulates that, and hands it on when nothing
/// critical was found.
fn finish(setup: &Setup, plan: &Plan, made: &mut Made) {
    let blank = format!("Bar D{}, {} out of the jaws", mm(setup.bar), mm(setup.out));
    let options = PostOptions {
        program_name: "CYCLES".into(),
        // one G76 for each thread, as an operator would write it
        linuxcnc_g76: true,
        blank: Some(blank.clone()),
        ..PostOptions::default()
    };
    let mut written = plan.clone();
    // what the program's head calls the part's length: how far the steps go
    let (head, standing) = (&mut written.workpiece, front_of(&plan.remaining_material()));
    if head.parting_width <= 0.0 {
        let all = plan.operations.iter().flat_map(|o| o.path.segments());
        let deepest = all.filter(|(_, m)| m.kind.cuts()).map(|(_, m)| m.to.z);
        head.length = deepest.fold(standing, f64::min).abs();
    }
    let program = post(&written, &setup.machine, Dialect::LinuxCnc, &options);
    let back = intuicam_project::read_back(plan, &program, &setup.machine, options.deviation());
    let all = || plan.warnings.iter().chain(&back.findings);
    let say = |f: &Finding| sentence(&f.message);
    for f in all() {
        let to = if f.is_critical() {
            &mut made.critical
        } else {
            &mut made.notes
        };
        let text = say(f);
        if !to.contains(&text) {
            to.push(text);
        }
    }
    if !made.critical.is_empty() {
        return;
    }
    let mut manifest = Manifest::new(
        concat!("IntuiGUI ", env!("CARGO_PKG_VERSION")),
        "cycles",
        setup.machine.name.clone(),
        setup.material.name.clone(),
    );
    manifest.setups.push(handoff::setup(
        1, None, PROGRAM, plan, &program, &back, blank, false,
    ));
    made.files = vec![
        (PROGRAM.into(), program.text),
        ("cycles.intuijob".into(), manifest.to_json()),
    ];
}

#[cfg(test)]
mod tests;
