//! Whether a plain program runs the tool tip into the jaws, or at rapid into the bar
//! (issue #197).
//!
//! A program written by hand says nothing about the bar, so the operator gives it
//! ([`Bar`]): the diameter, how far it stands out of the jaws and where its front end is.
//! Then every move is followed, in the order the machine makes them:
//!
//! * no move may go behind the front of the jaws, at a feed or at rapid, but for a drill on
//!   the axis and what follows it into the hole;
//! * a rapid may not enter what is left of the bar. The feeds before it take material away.
//!
//! Only the tip is followed. The width of the insert is not known, so material beside a
//! plunge ([`INSERT_MM`]) counts as gone. Nor is the size of a drill: once the bar is
//! drilled, a rapid may go in through the front end at any radius, as deep as the hole.
//! The holder, the slide and the tailstock are not checked. A crash can therefore be missed,
//! and the page says what was looked at.

use intuicam_geom::lathe::Zr;
use intuicam_nc::{ByHand, Motion, MotionKind};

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
}

/// What was found, and how far the program was followed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Followed {
    /// The first move into the jaws and the first into the bar.
    pub crashes: Vec<Crash>,
    /// The line from which moves have another zero than the one the bar is given in, or a
    /// position that is not known. They were not followed.
    pub until: Option<usize>,
}

/// Length of one slice of the bar, mm.
const SLICE: f64 = 0.2;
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

/// What is left of the bar: the radius of each slice from the front end backwards.
struct Left {
    front: f64,
    radius: Vec<f64>,
    /// How deep it is drilled, `Z`.
    drilled: Option<f64>,
}

impl Left {
    fn new(bar: &Bar) -> Left {
        let slices = (bar.out.max(0.0) / SLICE).ceil();
        Left {
            front: bar.front,
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            radius: vec![bar.diameter * 0.5; slices.min(1e5) as usize + 1],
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

    fn holds(&self, p: Zr) -> bool {
        p.r.abs() < self.at(p.z) - TOUCH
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

/// Follows the tip through the program.
#[must_use]
pub fn follow(p: &ByHand, bar: &Bar, setup: &Setup) -> Followed {
    let mut out = Followed::default();
    let (mut jaws, mut hit) = (None, None);
    let mut left = Left::new(bar);
    let front_of_jaws = bar.front - bar.out;
    let radius = bar.diameter * 0.5;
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
        let (lo, _) = bounds(m);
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
            hole = false;
            continue;
        }
        let rapid = matches!(m.kind, MotionKind::Rapid);
        if lo.z > bar.front || rapid && lo.r > radius && !behind {
            hole = false;
            continue;
        }
        // how far this move goes behind the front of the jaws
        let mut deepest = 0.0_f64;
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
                if hit.is_none() && now && (!inside && !hole || hole && too_deep) {
                    hit = Some(Crash::Bar {
                        line: m.line,
                        at: q,
                    });
                }
                inside = now;
            } else {
                left.cut(before, q, m.to.r.abs() > CENTRE);
            }
            before = q;
        }
        if deepest > JAW_TOUCH {
            jaws = jaws.or(Some((m.line, deepest)));
        }
    }
    let jaws = jaws.map(|(line, behind)| Crash::Jaws { line, behind });
    out.crashes = jaws.into_iter().chain(hit).collect();
    out.crashes.sort_by_key(|c| match c {
        Crash::Jaws { line, .. } | Crash::Bar { line, .. } => *line,
    });
    out
}

#[cfg(test)]
mod tests {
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
        found(moves)
            .iter()
            .map(|c| match c {
                Crash::Jaws { line, .. } | Crash::Bar { line, .. } => *line,
            })
            .collect()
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
            let f = follow_text(text, bar);
            assert_eq!(f, Followed::default(), "{name}");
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
