//! What to do about a size the scan found outside its limits, while the part is still in the
//! chuck: which tool finished it, and how much its wear has to change (issue #179).
//!
//! One wear moves everything the tool finished, so a correction is offered only where it brings
//! all those sizes inside their limits, by ISO 14253-1: with the uncertainty of the measurement
//! to spare.

use intuicam_cam::{MoveKind, Operation};
use intuicam_geom::Zr;

use crate::report::Row;

/// How near (mm of radius) a tool passes to a surface that it cuts at all. Own choice.
const NEAR: f64 = 0.3;
/// Two passes this near (mm) to each other are at the same depth.
const SAME: f64 = 0.002;
/// Step along a move (mm).
const STEP: f64 = 0.05;

/// The change for one tool.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Correction {
    pub tool: u32,
    /// The sizes it finished, as on the drawing.
    pub sizes: Vec<String>,
    /// How much thicker they shall become (mm of diameter), negative for thinner; `None` when
    /// no single change brings them all inside.
    pub change: Option<f64>,
    /// One of them is too small on this part, which no cut puts right.
    pub too_small: bool,
}

/// The smallest radius the outline, with its reference point on `z`, has at `at`.
fn lowest(outline: &[Zr], z: f64, at: f64) -> Option<f64> {
    let x = at - z;
    let edges = outline.iter().zip(outline.iter().cycle().skip(1));
    edges
        .filter(|(a, b)| a.z.min(b.z) <= x && x <= a.z.max(b.z))
        .map(|(a, b)| {
            if (b.z - a.z).abs() < 1e-9 {
                a.r.min(b.r)
            } else {
                a.r + (x - a.z) / (b.z - a.z) * (b.r - a.r)
            }
        })
        .min_by(f64::total_cmp)
}

/// How deep (radius, mm) the operation cuts at `at`.
fn depth(o: &Operation, at: f64) -> Option<f64> {
    let cuts = o.path.segments().filter(|(_, m)| m.kind != MoveKind::Rapid);
    cuts.flat_map(|(a, m)| {
        let n = (a.distance(m.to) / STEP).ceil().max(1.0) as u32;
        (0..=n).filter_map(move |i| {
            let t = f64::from(i) / f64::from(n);
            let r = a.r + t * (m.to.r - a.r);
            lowest(&o.outline, a.z + t * (m.to.z - a.z), at).map(|low| r + low)
        })
    })
    .min_by(f64::total_cmp)
}

/// The tool that cut last what is left at `at`, near the radius `r`.
fn finisher(operations: &[Operation], at: f64, r: f64) -> Option<u32> {
    let outside = operations
        .iter()
        .filter(|o| !o.internal && o.thread.is_none());
    let passes: Vec<(u32, f64)> = outside
        .filter_map(|o| Some((o.tool_number, depth(o, at)?)))
        .filter(|(_, d)| (d - r).abs() < NEAR)
        .collect();
    let deepest = passes.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let last = passes.iter().rev().find(|p| p.1 < deepest + SAME);
    last.map(|p| p.0)
}

/// The corrections for the tools that finished a size outside its limits.
pub(crate) fn corrections(rows: &[Row], operations: &[Operation]) -> Vec<Correction> {
    struct Size<'a> {
        row: &'a Row,
        tool: u32,
        limits: [f64; 2],
        value: f64,
        uncertainty: f64,
    }
    let sizes: Vec<Size> = rows
        .iter()
        .filter_map(|row| {
            let ([Some(low), Some(high)], Some([front, back]), Some((value, uncertainty))) =
                (row.limits, row.at, row.measured)
            else {
                return None;
            };
            let tool = finisher(operations, (front + back) / 2.0, (low + high) / 4.0)?;
            Some(Size {
                row,
                tool,
                limits: [low, high],
                value,
                uncertainty,
            })
        })
        .collect();
    let outside = |s: &&Size| s.value < s.limits[0] || s.value > s.limits[1];
    let mut tools: Vec<u32> = sizes.iter().filter(outside).map(|s| s.tool).collect();
    tools.sort_unstable();
    tools.dedup();
    tools
        .into_iter()
        .map(|tool| {
            let of: Vec<&Size> = sizes.iter().filter(|s| s.tool == tool).collect();
            let least = of
                .iter()
                .map(|s| s.limits[0] + s.uncertainty - s.value)
                .fold(f64::NEG_INFINITY, f64::max);
            let most = of
                .iter()
                .map(|s| s.limits[1] - s.uncertainty - s.value)
                .fold(f64::INFINITY, f64::min);
            // to the middle of the limits, on average
            let middle = of
                .iter()
                .map(|s| (s.limits[0] + s.limits[1]) / 2.0 - s.value)
                .sum::<f64>()
                / of.len() as f64;
            let mut names: Vec<String> = of.iter().map(|s| s.row.label.clone()).collect();
            names.dedup();
            Correction {
                tool,
                sizes: names,
                // to 1 µm, as the tool table has it
                change: (least <= most)
                    .then(|| (middle.clamp(least, most) * 1000.0).round() / 1000.0),
                too_small: of.iter().any(|s| s.value < s.limits[0]),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use intuicam_project::Decision;

    use super::*;
    use crate::cycles::make::tests::turned_twice;

    fn row(at: f64, limits: [f64; 2], measured: f64) -> Row {
        Row {
            label: format!("Ø{}", (limits[0] + limits[1]) / 2.0),
            asked: (limits[0] + limits[1]) / 2.0,
            at: Some([at + 1.0, at - 1.0]),
            limits: limits.map(Some),
            measured: Some((measured, 0.003)),
            decision: Decision::Unmeasured,
        }
    }

    // Reference: closed form: a wear `c` moves every size by `2c`. The numbers are worked out
    // beside each case, with the uncertainty of 0.003 to spare (ISO 14253-1).
    #[test]
    fn a_change_has_to_suit_every_size_the_tool_finished() {
        let ops = turned_twice();
        let of = |a: f64, b: f64, wide: f64| {
            let rows = [
                row(-10.0, [19.95, 20.05], 20.0 + a),
                row(-25.0, [30.0 - wide, 30.0 + wide], 30.0 + b),
            ];
            corrections(&rows, &ops)
        };
        // -0.127 to -0.033 for the one, -0.007 to 0.087 for the other
        let c = of(0.08, -0.04, 0.05);
        assert_eq!(c.len(), 1, "{c:?}");
        assert_eq!(c[0].sizes.len(), 2);
        assert_eq!(c[0].change, None);
        // the mean of -0.08 and -0.04
        assert_eq!(of(0.08, 0.04, 0.05)[0].change, Some(-0.06));
        assert!(!of(0.08, 0.04, 0.05)[0].too_small);
        // the mean, -0.06, leaves the first outside: at least -0.073
        assert_eq!(of(0.12, 0.0, 0.2)[0].change, Some(-0.073));
        assert!(of(-0.08, -0.04, 0.05)[0].too_small);
        // nothing is outside, so nothing is asked for
        assert_eq!(of(0.04, -0.04, 0.05), []);
    }
}
