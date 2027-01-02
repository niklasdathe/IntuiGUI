//! Whether a plain program runs the tool into the jaws, or at rapid into the bar
//! (issues #197 and #229).
//!
//! A program written by hand says nothing about the bar, so the operator gives it
//! ([`Bar`]): the diameter, how far it stands out of the jaws and where its front end is.
//! Then every move is followed, in the order the machine makes them:
//!
//! * no move may go behind the front of the jaws, at a feed or at rapid, but for a drill on
//!   the axis and what follows it into the hole;
//! * a rapid may not enter what is left of the bar. The feeds before it take material away.
//!
//! Where the shape of the tool is known ([`crate::holder`]), its holder follows the tip:
//!
//! * no part of a holder may go behind the front of the jaws, within the chuck's radius;
//! * a holder may not touch what is left of the bar, at a feed or at rapid, and a boring bar
//!   has to fit into the hole it stands in.
//!
//! Of a tool whose shape is not known only the tip is followed. The width of its insert is
//! not known either, so material beside a plunge ([`INSERT_MM`]) counts as gone, and after
//! such a drill a rapid may go in through the front end at any radius, as deep as the hole.
//! The slide, the tailstock and the tools beside the one in use are not checked. A crash can
//! therefore be missed, and the page says what was looked at.

use intuicam_geom::lathe::Zr;
use intuicam_nc::{ByHand, Motion, MotionKind};

use crate::holder::{Shape, ShapeKind, Under};
use crate::readback::{Setup, bounds};

/// The bar in the chuck, mm, in the work offset in use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    /// Diameter.
    pub diameter: f64,
    /// `Z` of its front end.
    pub front: f64,
    /// How far it stands out of the jaws.
    pub out: f64,
}

/// Where the tip hits something.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Crash {
    /// Into the jaws, or beside them, this far behind their front, mm.
    Jaws {
        /// Program line.
        line: usize,
        /// How far behind the front of the jaws, mm.
        behind: f64,
    },
    /// At rapid into the bar.
    Bar {
        /// Program line.
        line: usize,
        /// Where the tip enters.
        at: Zr,
    },
    /// The holder reaches this far behind the front of the jaws, mm, though the tip does not.
    HolderJaws {
        /// Program line.
        line: usize,
        /// The tool.
        tool: u32,
        /// How far behind the front of the jaws, mm.
        behind: f64,
    },
    /// The holder touches the bar.
    HolderBar {
        /// Program line.
        line: usize,
        /// The tool.
        tool: u32,
        /// Where.
        at: Zr,
    },
}

impl Crash {
    /// The program line it happens in.
    #[must_use]
    pub fn line(&self) -> usize {
        match self {
            Crash::Jaws { line, .. }
            | Crash::Bar { line, .. }
            | Crash::HolderJaws { line, .. }
            | Crash::HolderBar { line, .. } => *line,
        }
    }
}

/// What was found, and how far the program was followed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Followed {
    /// The first move of each kind that hits something.
    pub crashes: Vec<Crash>,
    /// The tools of which only the tip was followed, because their shape is not known.
    pub tip_only: Vec<u32>,
    /// The line from which moves have another zero than the one the bar is given in, or a
    /// position that is not known. They were not followed.
    pub until: Option<usize>,
}

/// Length of one slice of the bar, mm.
pub(crate) const SLICE: f64 = 0.2;
/// Distance between two looks at a move, mm.
const STEP: f64 = 0.1;
/// How deep a rapid must go into the bar to count, mm: a rapid along a surface just turned
/// and one that ends on the front end are ordinary.
const TOUCH: f64 = 0.2;
/// How far behind the front of the jaws counts, mm.
const JAW_TOUCH: f64 = 0.01;
/// Material this near to a plunge may have been cut by the width of the insert, mm.
pub const INSERT_MM: f64 = 5.0;
/// A tip nearer to the axis than this drills, or has faced the end off, mm.
pub const CENTRE: f64 = 0.5;

/// How far a chuck reaches beyond the bar when the lathe's is not known, mm: what IntuiCAM
/// takes for it (`intuicam_tooling::Chuck::body`).
const CHUCK_OVER_BAR: f64 = 30.0;
/// How far the jaws reach beyond the bar at least, mm.
const JAWS_OVER_BAR: f64 = 10.0;

/// What is left of the bar: the radius of each slice from the front end backwards.
struct Left {
    front: f64,
    radius: Vec<f64>,
    /// Radius of the hole in each slice: 0 for none, infinite after a drill of a size that
    /// is not known.
    bore: Vec<f64>,
    /// How deep it is drilled, `Z`.
    drilled: Option<f64>,
}

impl Left {
    fn new(bar: &Bar) -> Left {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let slices = (bar.out.max(0.0) / SLICE).ceil().min(1e5) as usize + 1;
        Left {
            front: bar.front,
            radius: vec![bar.diameter * 0.5; slices],
            bore: vec![0.0; slices],
            drilled: None,
        }
    }

    /// The slice at `z`, if the bar reaches there. Behind the jaws' front it is the last one.
    fn slice(&self, z: f64) -> Option<usize> {
        let n = (self.front - z) / SLICE;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        (n >= 0.0).then(|| (n as usize).min(self.radius.len() - 1))
    }

    /// The least radius left at `z` and in the slices next to it.
    fn at(&self, z: f64) -> f64 {
        let Some(i) = self.slice(z) else { return 0.0 };
        if i == 0 && self.front - z < TOUCH {
            return 0.0;
        }
        let near = &self.radius[i.saturating_sub(1)..(i + 2).min(self.radius.len())];
        near.iter().copied().fold(f64::INFINITY, f64::min)
    }

    /// The greatest radius of the hole at `z` and in the slices next to it.
    fn bore_at(&self, z: f64) -> f64 {
        let Some(i) = self.slice(z) else { return 0.0 };
        let near = &self.bore[i.saturating_sub(1)..(i + 2).min(self.bore.len())];
        near.iter().copied().fold(0.0, f64::max)
    }

    fn holds(&self, p: Zr) -> bool {
        let (r, bore) = (p.r.abs(), self.bore_at(p.z));
        let in_bore = bore > 0.0 && bore.is_finite() && r <= bore + TOUCH;
        r < self.at(p.z) - TOUCH && !in_bore
    }

    /// Where a holder at `c` touches the bar from outside or from the front.
    fn touches(&self, c: Zr, holder: &Under) -> Option<Zr> {
        holder
            .at(c)
            .find(|p| p.r < self.at(p.z) - TOUCH)
            .map(|p| Zr::new(p.z, p.r.max(0.0)))
    }

    /// Where a boring bar, the outermost points of which are given, is thicker than the hole
    /// it stands in.
    fn too_tight(&self, c: Zr, body: &Under) -> Option<Zr> {
        body.at(c).find(|p| {
            let bore = self.bore_at(p.z);
            // not deeper than any hole: that is for the tip to say
            self.at(p.z) > c.r && bore > 0.0 && p.r > bore + TOUCH
        })
    }

    /// Takes away what a tool of known shape cuts with its reference point at `c`.
    fn cut_by(&mut self, c: Zr, shape: &Shape) {
        match &shape.kind {
            ShapeKind::Outside { insert, .. } => {
                for p in insert.at(c) {
                    if let Some(i) = self.slice(p.z) {
                        self.radius[i] = self.radius[i].min(p.r.max(0.0));
                    }
                }
            }
            ShapeKind::Boring { insert, .. } => {
                // the insert is that of an outside tool, turned over
                for p in insert.at(Zr::new(c.z, 0.0)) {
                    if let Some(i) = self.slice(p.z) {
                        self.bore[i] = self.bore[i].max(c.r - p.r);
                    }
                }
            }
            ShapeKind::Drill {
                radius, half_point, ..
            } => {
                let Some(deep) = self.slice(c.z) else { return };
                self.drilled = Some(self.drilled.map_or(c.z, |d| d.min(c.z)));
                for i in 0..=deep {
                    #[allow(clippy::cast_precision_loss)]
                    let z = self.front - i as f64 * SLICE;
                    let r = ((z - c.z) * half_point.tan()).clamp(0.01, *radius);
                    self.bore[i] = self.bore[i].max(r);
                }
            }
        }
    }

    /// Takes away what a feed cuts on its way from `a` to `b`, one step apart. A plunge that
    /// is a `groove` may have cut to both sides of the tip, one that faces the end off only
    /// what is in front of it.
    fn cut(&mut self, a: Zr, b: Zr, groove: bool) {
        let r = b.r.abs();
        let along = (b.z - a.z).abs() >= (b.r - a.r).abs();
        if along && r <= CENTRE {
            if self.slice(b.z).is_some() {
                self.drilled = Some(self.drilled.map_or(b.z, |d| d.min(b.z)));
            }
            if let Some(i) = self.slice(b.z) {
                self.bore[..=i].fill(f64::INFINITY);
            }
            return;
        }
        let Some(here) = self.slice(b.z) else { return };
        let (from, to) = if along {
            (here, here)
        } else if r <= CENTRE {
            // faced or parted off: what was in front is gone
            (0, here)
        } else {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let beside = (INSERT_MM / SLICE) as usize;
            (
                here.saturating_sub(beside),
                here + if groove { beside } else { 0 },
            )
        };
        let to = to.min(self.radius.len() - 1);
        for left in &mut self.radius[from..=to] {
            *left = left.min(if r <= CENTRE { 0.0 } else { r });
        }
    }

    /// Whether the tip, one step after `a`, is at `b` in a hole that was drilled. It gets
    /// there through the front end only (`was` says that it is there already), and leaves it
    /// there or outside the bar.
    fn in_the_hole(&self, was: bool, a: Zr, b: Zr, radius: f64) -> bool {
        if self.at(b.z) <= 0.0 || b.r.abs() >= radius {
            return false;
        }
        was || self.drilled.is_some() && self.at(a.z) <= 0.0
    }
}

/// The points a move goes through, at most [`STEP`] apart, without its start.
#[must_use]
pub fn points(m: &Motion) -> Vec<Zr> {
    let (dz, dr) = (m.to.z - m.from.z, m.to.r - m.from.r);
    let split = |length: f64| (length / STEP).ceil().clamp(1.0, 1e5);
    if let MotionKind::Arc {
        clockwise, centre, ..
    } = m.kind
    {
        let angle = |p: Zr| (p.r - centre.r).atan2(p.z - centre.z);
        let radius = (m.from.r - centre.r).hypot(m.from.z - centre.z);
        let (start, end) = (angle(m.from), angle(m.to));
        // `G2` is clockwise seen with Z to the right and X up
        let turn = if clockwise { start - end } else { end - start };
        let mut turn = turn.rem_euclid(std::f64::consts::TAU);
        if turn < 1e-9 {
            turn = std::f64::consts::TAU;
        }
        let n = split(turn * radius);
        let sign = if clockwise { -1.0 } else { 1.0 };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        return (1..=n as usize)
            .map(|i| {
                #[allow(clippy::cast_precision_loss)]
                let a = start + sign * turn * i as f64 / n;
                Zr::new(centre.z + radius * a.cos(), centre.r + radius * a.sin())
            })
            .collect();
    }
    let n = split(dz.hypot(dr));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (1..=n as usize)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let t = i as f64 / n;
            Zr::new(m.from.z + t * dz, m.from.r + t * dr)
        })
        .collect()
}

/// Whether the coordinates of a move with this `shift` count from the zero in use: the
/// machine position less the zero is the offset of one of the tools, or none.
fn same_zero(shift: Zr, setup: &Setup) -> bool {
    let tools = setup.tools.iter().flatten().map(|(_, o)| *o);
    [Zr::new(0.0, 0.0), setup.tool_offset]
        .into_iter()
        .chain(tools)
        .any(|o| {
            let (z, r) = (shift.z - setup.zero.z - o.z, shift.r - setup.zero.r - o.r);
            z.abs() < 2e-3 && r.abs() < 2e-3
        })
}

/// Follows a holder behind its tip.
struct Behind<'a> {
    tool: u32,
    shape: &'a Shape,
    front_of_jaws: f64,
    /// Radius of the chuck.
    chuck: f64,
    /// Outermost points of a boring bar, which depend on the radius of its tip.
    body: Option<(f64, Under)>,
}

impl Behind<'_> {
    /// The reference point of the shape when the programmed point is at `q`. A tool on the
    /// other side of the axis (`X` below 0) works as its mirror image.
    fn reference(&self, q: Zr) -> Zr {
        let r = if q.r < -CENTRE { -q.r } else { q.r };
        Zr::new(q.z, r) + self.shape.offset
    }

    /// Whether a move within these bounds can bring the holder to the bar or the chuck.
    fn is_near(&self, lo: Zr, hi: Zr, bar_front: f64, radius: f64) -> bool {
        let holder = match &self.shape.kind {
            ShapeKind::Outside { holder, .. } | ShapeKind::Drill { holder, .. } => holder,
            ShapeKind::Boring { .. } => return lo.z <= bar_front && lo.r <= radius,
        };
        let (z, low) = (lo.z + self.shape.offset.z + holder.z0, holder.lowest());
        // a move that crosses the axis may come from its other side
        let r = if lo.r < 0.0 && hi.r > 0.0 {
            0.0
        } else {
            lo.r.abs().min(hi.r.abs())
        };
        let reach = if z < self.front_of_jaws {
            self.chuck.max(radius)
        } else {
            radius
        };
        z <= bar_front && r + self.shape.offset.r + low < reach
    }

    /// How far the holder reaches behind the front of the jaws, mm.
    fn in_jaws(&self, q: Zr) -> f64 {
        let (ShapeKind::Outside { holder, .. } | ShapeKind::Drill { holder, .. }) =
            &self.shape.kind
        else {
            return 0.0;
        };
        holder
            .at(self.reference(q))
            .find(|p| p.r < self.chuck)
            // the points stand in the middle of their slices
            .map_or(0.0, |p| self.front_of_jaws - (p.z - SLICE * 0.5))
    }

    /// Where the holder touches what is left of the bar.
    fn in_bar(&mut self, q: Zr, left: &Left) -> Option<Zr> {
        let c = self.reference(q);
        match &self.shape.kind {
            ShapeKind::Outside { holder, .. } | ShapeKind::Drill { holder, .. } => {
                left.touches(c, holder)
            }
            ShapeKind::Boring { tool, .. } => {
                if left.slice(c.z).is_none() || c.r <= 0.0 {
                    return None;
                }
                if self
                    .body
                    .as_ref()
                    .is_none_or(|(r, _)| (r - c.r).abs() > 0.02)
                {
                    self.body = Some((c.r, Under::outermost(&tool.boring_bar_parts(c.r))));
                }
                left.too_tight(c, &self.body.as_ref()?.1)
            }
        }
    }
}

/// Follows the tool through the program.
#[must_use]
pub fn follow(p: &ByHand, bar: &Bar, setup: &Setup) -> Followed {
    let mut out = Followed::default();
    let (mut jaws, mut hit) = (None, None);
    let (mut holder_jaws, mut holder_bar) = (None, None);
    let mut left = Left::new(bar);
    let front_of_jaws = bar.front - bar.out;
    let radius = bar.diameter * 0.5;
    let chuck = match setup.chuck_radius {
        Some(r) => r.max(radius + JAWS_OVER_BAR),
        None => radius + CHUCK_OVER_BAR,
    };
    let mut behind_tip: Option<Behind> = None;
    let (mut last, mut hole) = (None, false);
    let other = p.unknown_offsets.iter().map(|(line, _)| *line).min();
    for (m, shift) in p.program.motions.iter().zip(&p.shifts) {
        let unknown = match shift {
            Some(s) => !same_zero(*s, setup),
            // the offset of the tool may be what is missing, and the tip is where it is
            None => other.is_some(),
        };
        if unknown {
            out.until = Some(other.filter(|_| shift.is_none()).unwrap_or(m.line));
            break;
        }
        let (lo, hi) = bounds(m);
        let tool = m.tool.unwrap_or(0);
        if behind_tip.as_ref().is_none_or(|b| b.tool != tool) {
            let shape = setup.shapes.iter().find(|s| s.number == tool);
            if shape.is_none() && !out.tip_only.contains(&tool) {
                out.tip_only.push(tool);
            }
            behind_tip = shape.map(|shape| Behind {
                tool,
                shape,
                front_of_jaws,
                chuck,
                body: None,
            });
        }
        // the start of the first moves after a tool change is not known: judge where they end
        let jumped = last.is_some_and(|l: Zr| (l.z - m.from.z).hypot(l.r - m.from.r) > STEP);
        last = Some(m.to);
        if hit.is_none() && jumped && left.holds(m.from) {
            hit = Some(Crash::Bar {
                line: m.line,
                at: m.from,
            });
        }
        let behind = front_of_jaws - lo.z > JAW_TOUCH;
        if matches!(m.kind, MotionKind::ThreadCycle(_)) {
            if behind {
                jaws = jaws.or(Some((m.line, front_of_jaws - lo.z)));
            }
            if let Some(b) = behind_tip.as_ref().filter(|_| jaws.is_none()) {
                let deep = b.in_jaws(lo);
                if deep > JAW_TOUCH {
                    holder_jaws = holder_jaws.or(Some((m.line, tool, deep)));
                }
            }
            hole = false;
            continue;
        }
        let rapid = matches!(m.kind, MotionKind::Rapid);
        let holder_near = behind_tip
            .as_ref()
            .is_some_and(|b| b.is_near(lo, hi, bar.front, radius));
        if !holder_near && (lo.z > bar.front || rapid && lo.r > radius && !behind) {
            hole = false;
            continue;
        }
        // how far this move goes behind the front of the jaws
        let (mut deepest, mut holder_deepest) = (0.0_f64, 0.0_f64);
        let mut before = m.from;
        let mut inside = left.holds(before);
        for q in points(m) {
            hole = left.in_the_hole(hole, before, q, radius);
            // a drill and a boring bar pass between the jaws, inside the bar
            if !hole && q.r.abs() > CENTRE {
                deepest = deepest.max(front_of_jaws - q.z);
            }
            if rapid {
                let now = left.holds(q);
                let too_deep = left.drilled.is_some_and(|d| q.z < d - TOUCH);
                // in a hole of known size a rapid may not go into its wall either
                let wall = !hole || left.bore_at(q.z).is_finite();
                if hit.is_none() && now && (!inside && wall || hole && too_deep) {
                    hit = Some(Crash::Bar {
                        line: m.line,
                        at: q,
                    });
                }
                inside = now;
            } else {
                let groove = m.to.r.abs() > CENTRE;
                cut(&mut left, behind_tip.as_ref(), before, q, hole, groove);
            }
            if holder_near && let Some(b) = &mut behind_tip {
                holder_deepest = holder_deepest.max(b.in_jaws(q));
                if holder_bar.is_none() && hit.is_none() {
                    holder_bar = b.in_bar(q, &left).map(|at| (m.line, tool, at));
                }
            }
            before = q;
        }
        if deepest > JAW_TOUCH {
            jaws = jaws.or(Some((m.line, deepest)));
        }
        // where the tip is behind them the holder is no news
        if holder_deepest > JAW_TOUCH && jaws.is_none() {
            holder_jaws = holder_jaws.or(Some((m.line, tool, holder_deepest)));
        }
    }
    let jaws = jaws.map(|(line, behind)| Crash::Jaws { line, behind });
    let holder_jaws =
        holder_jaws.map(|(line, tool, behind)| Crash::HolderJaws { line, tool, behind });
    let holder_bar = holder_bar.map(|(line, tool, at)| Crash::HolderBar { line, tool, at });
    let all = [jaws, hit, holder_jaws, holder_bar];
    out.crashes = all.into_iter().flatten().collect();
    out.crashes.sort_by_key(Crash::line);
    out
}

/// Takes away what a feed cuts from `a` to `b`: with the shape of the tool where it is known,
/// else from the wall of the hole when the tip is in one (`hole`) of known size.
fn cut(left: &mut Left, tool: Option<&Behind>, a: Zr, b: Zr, hole: bool, groove: bool) {
    let Some(t) = tool else {
        if hole
            && b.r.abs() > CENTRE
            && left.bore_at(b.z) > 0.0
            && left.bore_at(b.z).is_finite()
            && let Some(i) = left.slice(b.z)
        {
            left.bore[i] = left.bore[i].max(b.r.abs());
        } else {
            left.cut(a, b, groove);
        }
        return;
    };
    left.cut_by(t.reference(b), t.shape);
    let faced = b.r.abs() <= CENTRE && (b.z - a.z).abs() < (b.r - a.r).abs();
    if faced && matches!(t.shape.kind, ShapeKind::Outside { .. }) {
        left.cut(a, b, groove);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use intuigui_protocol::ToolEntry;

    use super::*;
    use crate::readback::Plain;

    const HEAD: &str = "G21 G18 G90 G7 G94 F100\nG0 X60 Z10\n";

    fn setup() -> Setup {
        Setup {
            work_offset: Some(1),
            tools: Some(vec![(1, Zr::new(0.0, 0.0)), (2, Zr::new(-30.0, 10.0))]),
            ..Setup::default()
        }
    }

    fn follow_text(text: &str, bar: Bar) -> Followed {
        let setup = setup();
        let read = Plain::new(text).read(&setup);
        follow(&read.unwrap_or_else(|e| panic!("{e}")), &bar, &setup)
    }

    /// A bar of 30 mm that stands 40 mm out of the jaws, zero on its front end.
    fn found(moves: &str) -> Vec<Crash> {
        let bar = Bar {
            diameter: 30.0,
            front: 0.0,
            out: 40.0,
        };
        follow_text(&format!("{HEAD}{moves}\nM30\n"), bar).crashes
    }

    fn lines(moves: &str) -> Vec<usize> {
        found(moves).iter().map(Crash::line).collect()
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    // Reference: closed form. The jaws begin 40 mm behind the front end; X is a diameter
    // (G7), so X 32 is 1 mm above the bar.
    #[test]
    fn moves_behind_the_front_of_the_jaws() {
        let c = found("G0 X32\nG1 Z-42.5");
        assert!(
            matches!(c[..], [Crash::Jaws { line: 4, behind }] if near(behind, 2.5)),
            "{c:?}"
        );
        assert!(found("G0 X32\nG1 Z-40").is_empty());
        // on the way down to the bar the tip is behind them only where it is above it
        let c = found("G0 X50 Z-30\nG0 X30.5 Z-50");
        assert!(matches!(c[..], [Crash::Jaws { line: 4, .. }]), "{c:?}");
        // so does the tip that turns the bar down
        assert_eq!(lines("G0 X27 Z2\nG1 Z-41"), [4]);
        // a drill inside the bar passes between them
        assert!(found("G0 X0 Z2\nG1 Z-45\nG0 Z5").is_empty());
    }

    // Reference: `arc_bounds` of IntuiCAM, which is compared with LinuxCNC's interpreter: the
    // points of an arc fill the same box, whichever way round it goes.
    #[test]
    fn an_arc_goes_the_way_the_machine_does() {
        for turn in ["G2", "G3"] {
            let text = format!("{HEAD}G0 X40 Z-20\n{turn} X60 Z-10 I10 K0\nM30\n");
            let read = Plain::new(&text).read(&setup());
            let read = read.unwrap_or_else(|e| panic!("{e}"));
            let arc = &read.program.motions[2];
            let (lo, hi) = bounds(arc);
            let (mut a, mut b) = (arc.from, arc.from);
            for p in points(arc) {
                a = Zr::new(a.z.min(p.z), a.r.min(p.r));
                b = Zr::new(b.z.max(p.z), b.r.max(p.r));
            }
            for (x, y) in [(a.z, lo.z), (a.r, lo.r), (b.z, hi.z), (b.r, hi.r)] {
                assert!((x - y).abs() < 1e-3, "{turn}: {x} {y}");
            }
        }
    }

    // Reference: closed form: the bar is the cylinder of 15 mm radius behind Z 0.
    #[test]
    fn rapids_into_the_bar() {
        let c = found("G0 X20\nG0 Z-5");
        assert!(
            matches!(c[..], [Crash::Bar { line: 4, at }] if near(at.r, 10.0) && at.z > -0.5),
            "{c:?}"
        );
        assert_eq!(lines("G0 X20 Z-5"), [3], "slanted, through the front end");
        assert_eq!(lines("G0 X40 Z-20\nG0 X25"), [4]);
        assert_eq!(lines("G0 X0 Z1\nG0 Z-5"), [4], "a drill into the full bar");
        // up to the surfaces is ordinary
        assert!(lines("G0 X30 Z0\nG0 Z-20\nG0 X50\nG0 Z0\nG0 X0").is_empty());
    }

    // Reference: closed form: what a feed passed over is air for the next rapid.
    #[test]
    fn feeds_take_the_bar_away() {
        let turned = "G0 X20 Z1\nG1 Z-20\nG0 X32\nG0 Z1\nG0 X20";
        assert!(lines(&format!("{turned}\nG0 Z-19.5")).is_empty());
        assert_eq!(
            lines(&format!("{turned}\nG0 Z-25")),
            [8],
            "past the shoulder"
        );
        assert_eq!(lines(&format!("{turned}\nG0 X18\nG0 Z-5")), [9], "below it");
        // faced in slices: what stood in front is gone
        let faced = "G0 X32 Z-3\nG1 X0\nG0 Z2\nG0 X32";
        assert!(lines(&format!("{faced}\nG0 Z-2\nG0 X4")).is_empty());
        assert_eq!(lines(&format!("{faced}\nG0 Z-4\nG0 X4")), [8]);
        // a groove, in and out, and once more beside it
        let groove = "G0 X32 Z-20\nG1 X20\nG0 X32\nG0 Z-18\nG1 X20\nG0 X32";
        assert!(lines(groove).is_empty());
    }

    // Reference: peck drilling (LinuxCNC G-code reference, G83: rapid back to the depth
    // reached), then a boring bar that goes in at rapid.
    #[test]
    fn a_drilled_hole_may_be_entered_as_deep_as_it_is() {
        let drilled = "G0 X0 Z2\nG1 Z-10\nG0 Z2\nG0 Z-9.8\nG1 Z-20\nG0 Z2";
        assert!(lines(&format!("{drilled}\nG0 X12\nG0 Z-19")).is_empty());
        assert_eq!(lines(&format!("{drilled}\nG0 Z-22")), [9]);
        assert_eq!(lines(&format!("{drilled}\nG0 X40\nG0 Z-10\nG0 X12")), [11]);
    }

    // Reference: LinuxCNC G-code reference: `G43` changes the tool offset, not where the tip
    // is; `G92` and another work offset move the zero, so the bar is not where it was given.
    #[test]
    fn another_zero_ends_it() {
        let bar = Bar {
            diameter: 30.0,
            front: 0.0,
            out: 40.0,
        };
        let f = follow_text(
            &format!("{HEAD}T2 M6 G43\nG0 X20\nG0 Z-5\nG1 Z-6\nM30\n"),
            bar,
        );
        assert!(
            matches!(f.crashes[..], [Crash::Bar { line: 5, .. }]) && f.until.is_none(),
            "{f:?}"
        );
        for (zero, line) in [("G92 X60 Z100", 4), ("G55", 3)] {
            let f = follow_text(&format!("{HEAD}{zero}\nG0 X20\nG0 Z-5\nM30\n"), bar);
            assert_eq!((f.crashes.len(), f.until), (0, Some(line)), "{zero}: {f:?}");
        }
    }

    /// The tools an IntuiCAM program names in its head,
    /// `(T1 SCLCR1212-06 right, turning - r0.4 orientation 2)`, and their shapes.
    fn table(text: &str) -> Arc<Vec<Shape>> {
        let entry = |l: &str| {
            let (name, end) = l.strip_prefix("(T")?.rsplit_once(" - r")?;
            let (number, name) = name.split_once(' ')?;
            let (r, q) = end.strip_suffix(')')?.split_once(" orientation ")?;
            Some(tool(
                number.parse().ok()?,
                r.parse().ok()?,
                q.parse().ok()?,
                name,
            ))
        };
        let tools: Vec<ToolEntry> = text.lines().filter_map(entry).collect();
        Shape::of_table(&tools)
    }

    fn tool(number: u32, nose_radius: f64, orientation: u8, name: &str) -> ToolEntry {
        ToolEntry {
            number,
            pocket: None,
            x_offset: 0.0,
            z_offset: 0.0,
            x_wear: 0.0,
            z_wear: 0.0,
            nose_radius,
            orientation: Some(orientation),
            comment: name.into(),
        }
    }

    fn tools_of(text: &str) -> Vec<u32> {
        let mut used = Vec::new();
        let read = Plain::new(text).read(&setup());
        for m in &read.unwrap_or_else(|e| panic!("{e}")).program.motions {
            let t = m.tool.unwrap_or(0);
            if !used.contains(&t) {
                used.push(t);
            }
        }
        used
    }

    /// What `moves` hit with the tools of the ModuLathe's table, in a bar of 30 mm that
    /// stands 40 mm out of the jaws.
    fn with_holders(moves: &str) -> Vec<Crash> {
        let shapes = Shape::of_table(&[
            tool(1, 0.4, 2, "SCLCR1212-06 right, turning, facing, chamfering"),
            tool(3, 0.4, 2, "SDNCN1212-07 neutral, turning"),
            tool(6, 0.4, 3, "SWUCR1012J06 right, boring"),
            tool(10, 0.0, 0, "DIN 1897 stub drill D5 <MK2 chuck>"),
            tool(13, 0.0, 0, "DIN 1897 stub drill D12 <MK2 chuck>"),
        ]);
        assert_eq!(shapes.len(), 5);
        let numbers = shapes.iter().map(|s| (s.number, Zr::new(0.0, 0.0)));
        let setup = Setup {
            work_offset: Some(1),
            tools: Some(numbers.collect()),
            shapes,
            ..Setup::default()
        };
        let read = Plain::new(&format!("{HEAD}{moves}\nM30\n")).read(&setup);
        let bar = Bar {
            diameter: 30.0,
            front: 0.0,
            out: 40.0,
        };
        follow(&read.unwrap_or_else(|e| panic!("{e}")), &bar, &setup).crashes
    }

    // Reference: ISO 5608 style N: the shank lies in the middle behind the cutting corner, so
    // half its width (11.9 / 2 mm, the measured shank of the 12 mm set) stands in front of
    // it. The jaws begin at Z -40: a tip at Z -36 leaves 4 mm, less than that half.
    #[test]
    fn a_holder_wider_than_its_tip_reaches_the_jaws() {
        let c = with_holders("T3 M6 G43\nG0 X31 Z2\nG1 X28\nZ-36\nG0 X60");
        let [
            Crash::HolderJaws {
                line: 6,
                tool: 3,
                behind,
            },
        ] = c[..]
        else {
            panic!("{c:?}")
        };
        let half = 11.9 / 2.0;
        assert!((behind - (half - 4.0)).abs() < 0.5, "{behind}");
        assert!(with_holders("T3 M6 G43\nG0 X31 Z2\nG1 X28\nZ-33\nG0 X60").is_empty());
        // the right-hand holder stands behind its corner and may come as near as the tip
        assert!(with_holders("T1 M6 G43\nG0 X31 Z2\nG1 X28\nZ-39\nG0 X60").is_empty());
    }

    // Reference: closed form: the chuck of the drill is far thicker than its hole, so the
    // drill goes in no deeper than it stands out of the chuck: DIN 1897:2006 gives a drill
    // of 5 mm a flute of 26 mm.
    #[test]
    fn the_chuck_of_a_drill_reaches_the_bar() {
        assert!(with_holders("T10 M6 G43\nG0 X0 Z2\nG1 Z-20\nG0 Z5").is_empty());
        let c = with_holders("T10 M6 G43\nG0 X0 Z2\nG1 Z-36\nG0 Z5");
        assert!(
            matches!(
                c[..],
                [Crash::HolderBar {
                    line: 5,
                    tool: 10,
                    ..
                }]
            ),
            "{c:?}"
        );
    }

    // Reference: IntuiCAM's `min_bore_diameter` of the SWUCR1012 bar, which is more than the
    // 5 mm hole and less than one of 24 mm.
    #[test]
    fn a_boring_bar_has_to_fit_into_its_hole() {
        let bored = |d: &str| {
            format!("T10 M6 G43\nG0 X0 Z2\nG1 Z-20\nG0 Z5\nT6 M6 G43\nG0 X{d} Z2\nG1 Z-12\nG0 Z5")
        };
        let c = with_holders(&bored("6"));
        assert!(
            matches!(
                c[..],
                [Crash::HolderBar {
                    line: 9,
                    tool: 6,
                    ..
                }]
            ),
            "{c:?}"
        );
        assert!(with_holders(&bored("24")).is_empty());
    }

    // Reference: closed form: the drill of 12 mm leaves a hole of 6 mm radius.
    #[test]
    fn the_size_of_the_drill_says_how_far_out_a_rapid_may_go_in() {
        let into = |d: &str| {
            let moves = format!("T13 M6 G43\nG0 X0 Z2\nG1 Z-20\nG0 Z5\nT0 M6\nG0 X{d}\nZ-10");
            with_holders(&moves)
        };
        assert!(into("11.8").is_empty());
        let c = into("14");
        assert!(matches!(c[..], [Crash::Bar { line: 9, .. }]), "{c:?}");
    }

    // Reference: programs that IntuiCAM posted and checked against bar and jaws itself. The
    // bar is the one in their header, with 1 mm to face off (as their facing step says).
    #[test]
    fn programs_intuicam_checked_hit_nothing() {
        let all = [
            include_str!("../../intuigui-app/tests/programs/jobs/collar.ngc"),
            include_str!("../../intuigui-app/tests/programs/parts/collar_shaft.ngc"),
            include_str!("../../intuigui-app/tests/programs/steps/showcase_shaft.ngc.expected"),
            include_str!("../../intuigui-app/tests/programs/steps/slender_shaft.ngc.expected"),
            include_str!(
                "../../intuigui-app/tests/programs/steps/slender_shaft_modulathe.ngc.expected"
            ),
            include_str!(
                "../../intuigui-app/tests/programs/steps/collar_shaft_modulathe.ngc.expected"
            ),
            include_str!("../../intuigui-app/tests/programs/steps/collar_shaft_fit.ngc.expected"),
            include_str!("../../intuigui-app/tests/programs/steps/stepped_ring.ngc.expected"),
            include_str!("../../intuigui-app/tests/programs/cycles/left.ngc.expected"),
            include_str!("../../intuigui-app/tests/programs/cycles/pin.ngc.expected"),
        ];
        for text in all {
            let after = |word: &str| {
                let (_, rest) = text.split_once(word).unwrap_or_else(|| panic!("{word}"));
                let end = rest
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(rest.len());
                rest[..end].parse::<f64>().unwrap_or_else(|e| panic!("{e}"))
            };
            let (diameter, long) = (after("(Bar D"), after("part length "));
            let bar = Bar {
                diameter,
                front: 1.0,
                out: long + 16.0,
            };
            let name = text.lines().nth(1).unwrap_or_default();
            let tips = Followed {
                tip_only: tools_of(text),
                ..Followed::default()
            };
            assert_eq!(follow_text(text, bar), tips, "{name}");
            // and nothing with their holders, on the smallest chuck and on a large one
            let shapes = table(text);
            let mut no_shape = tools_of(text);
            no_shape.retain(|t| shapes.iter().all(|s| s.number != *t));
            // IntuiCAM's generic set has no holders for grooving and threading
            let generic = text.contains("CNMG");
            assert_eq!(no_shape.is_empty(), !generic, "{name}: {no_shape:?}");
            // two true finds, to be solved in IntuiCAM: the head of the bar in the cone of the
            // hole (issue #713), and a bar thicker than its smallest bore (#714)
            let finds: &[(usize, u32)] = match generic {
                true => &[(137, 6)],
                false if text.contains("X6.587 Z-11.333\n") && text.contains("T7 A08H") => {
                    &[(199, 7)]
                }
                false => &[],
            };
            for chuck_radius in [None, Some(62.5)] {
                let setup = Setup {
                    shapes: shapes.clone(),
                    chuck_radius,
                    ..setup()
                };
                let read = Plain::new(text).read(&setup);
                let f = follow(&read.unwrap_or_else(|e| panic!("{e}")), &bar, &setup);
                let hits: Vec<(usize, u32)> = f
                    .crashes
                    .iter()
                    .map(|c| match c {
                        Crash::HolderBar { line, tool, .. } => (*line, *tool),
                        other => panic!("{name}: {other:?}"),
                    })
                    .collect();
                assert_eq!(hits, finds, "{name} {chuck_radius:?}");
                assert_eq!((&f.tip_only, f.until), (&no_shape, None), "{name}");
            }
            // the same bar held too short is found
            let short = Bar {
                out: long * 0.5,
                ..bar
            };
            let f = follow_text(text, short);
            assert!(
                f.crashes.iter().any(|c| matches!(c, Crash::Jaws { .. })),
                "{name}: {f:?}"
            );
        }
    }
}
