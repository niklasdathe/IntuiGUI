//! The shapes of the tools in the tool table, from IntuiCAM's tool sets (issue #229).
//!
//! A tool table has offsets, a nose radius and an orientation, but no holder. Its comment
//! names the tool, and a tool that one of IntuiCAM's sets has under the same number and name
//! ([`same_name`]) has a holder there (`intuicam_tooling::Tool`). [`crate::crash`] follows it
//! past the bar and the jaws.

use std::sync::{Arc, OnceLock};

use intuicam_geom::lathe::Zr;
use intuicam_tooling::{Tool, ToolKind, ToolLibrary};
use intuigui_protocol::ToolEntry;

use crate::crash::SLICE;

/// Whether a tool table's comment names the library tool `name`. LinuxCNC keeps about 40
/// characters of a comment (observed), so a shortened one counts too.
#[must_use]
pub fn same_name(comment: &str, name: &str) -> bool {
    let c = comment.trim();
    // a comment in a program or table has no Ø or ° and no brackets of its own (ISO 6983)
    let name = name
        .replace('Ø', "D")
        .replace('°', "deg")
        .replace('(', "<")
        .replace(')', ">");
    c.len() >= 8 && name.starts_with(c)
}

/// The edge of a region that faces the axis, or the one that faces away from it: one radius
/// for each slice along `Z`, about the tool's reference point.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Under {
    /// Where the first slice begins.
    pub(crate) z0: f64,
    r: Vec<f64>,
}

impl Under {
    /// The side of `parts` nearest to the axis.
    fn innermost(parts: &[Vec<Zr>]) -> Under {
        Under::edge(parts, f64::INFINITY, f64::min)
    }

    /// The side of `parts` farthest from the axis.
    pub(crate) fn outermost(parts: &[Vec<Zr>]) -> Under {
        Under::edge(parts, f64::NEG_INFINITY, f64::max)
    }

    fn edge(parts: &[Vec<Zr>], none: f64, pick: fn(f64, f64) -> f64) -> Under {
        let z = || parts.iter().flatten().map(|p| p.z);
        let (z0, z1) = (
            z().fold(f64::INFINITY, f64::min),
            z().fold(f64::NEG_INFINITY, f64::max),
        );
        if !(z0.is_finite() && z1 > z0) {
            return Under::default();
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let n = ((z1 - z0) / SLICE).ceil().min(1e4) as usize;
        #[allow(clippy::cast_precision_loss)]
        let slice = |i: usize| {
            let a = z0 + i as f64 * SLICE;
            let mut r = none;
            for part in parts {
                for (k, p) in part.iter().enumerate() {
                    if let Some((u, v)) = within(*p, part[(k + 1) % part.len()], a, a + SLICE) {
                        r = pick(pick(r, u), v);
                    }
                }
            }
            r
        };
        Under {
            z0,
            r: (0..n).map(slice).collect(),
        }
    }

    /// The edge with the reference point at `c`, a point in the middle of each slice.
    pub(crate) fn at(&self, c: Zr) -> impl Iterator<Item = Zr> + '_ {
        self.r.iter().enumerate().map(move |(i, r)| {
            #[allow(clippy::cast_precision_loss)]
            let z = self.z0 + (i as f64 + 0.5) * SLICE;
            Zr::new(c.z + z, c.r + r)
        })
    }

    /// Its least radius.
    pub(crate) fn lowest(&self) -> f64 {
        self.r.iter().copied().fold(f64::INFINITY, f64::min)
    }
}

/// The radii at the ends of the piece of the line from `p` to `q` between `z` `a` and `b`.
fn within(p: Zr, q: Zr, a: f64, b: f64) -> Option<(f64, f64)> {
    let (p, q) = if p.z <= q.z { (p, q) } else { (q, p) };
    if q.z < a || p.z > b {
        return None;
    }
    let r = |z: f64| match q.z - p.z {
        d if d > 1e-12 => p.r + (z - p.z) / d * (q.r - p.r),
        _ => p.r,
    };
    if q.z - p.z <= 1e-12 {
        return Some((p.r, q.r));
    }
    Some((r(p.z.max(a)), r(q.z.min(b))))
}

/// What a tool is like, as far as it can hit something.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ShapeKind {
    /// Works from outside: a turning tool, a blade, a threading tool.
    Outside {
        /// The side of its insert towards the axis.
        insert: Under,
        /// That of its holder.
        holder: Under,
    },
    /// Works in a hole, on a bar.
    Boring {
        /// The cutting side of its insert, as for an outside tool.
        insert: Under,
        /// The bar's outline depends on the radius it works at
        /// (`intuicam_tooling::Tool::boring_bar_parts`).
        tool: Box<Tool>,
    },
    /// Drills.
    Drill {
        /// Its radius, mm.
        radius: f64,
        /// Half its point angle, rad.
        half_point: f64,
        /// The chuck or collet that holds it.
        holder: Under,
    },
}

/// A tool of the tool table with its shape.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    /// Its number.
    pub number: u32,
    /// From the programmed point to the reference point of the shape, the centre of the nose.
    pub(crate) offset: Zr,
    pub(crate) kind: ShapeKind,
}

/// From the programmed point to the centre of the nose. Reference: LinuxCNC documentation,
/// "Lathe User Information", "Tool Orientation": 1 to 4 are the corners of the square about
/// the nose (2 the one towards the chuck and the axis), 5 to 8 the middles of its sides, 9
/// its centre. `None` for a number that is none.
fn to_centre(entry: &ToolEntry) -> Option<Zr> {
    let n = entry.nose_radius;
    let (z, r) = match entry.orientation.unwrap_or(0) {
        0 | 9 => (0.0, 0.0),
        1 => (-1.0, 1.0),
        2 => (1.0, 1.0),
        3 => (1.0, -1.0),
        4 => (-1.0, -1.0),
        _ => return None,
    };
    Some(Zr::new(z * n, r * n))
}

/// Whether the bar's known body fits into the smallest bore the tool set gives for it. Where
/// it does not, one of the two is wrong (the square 16 mm shank of IntuiCAM's generic set for
/// a bore of 16 mm, IntuiCAM issue #714), and the body is not used. [`BORE_ROOM_MM`] is the
/// uncertainty of the bodies measured on photos.
fn fits_its_smallest_bore(tool: &Tool) -> bool {
    let (ToolKind::Turning {
        min_bore_diameter, ..
    }
    | ToolKind::Grooving {
        min_bore_diameter, ..
    }
    | ToolKind::Threading {
        min_bore_diameter, ..
    }) = tool.kind
    else {
        return false;
    };
    let bore = min_bore_diameter * 0.5;
    let tip = bore - tool.nose_radius();
    // the clamping behind the bar stays outside, so one part that fits is enough
    let body = tool.boring_bar_parts(tip);
    let far = |part: &Vec<Zr>| part.iter().map(|p| p.r + tip).fold(0.0, f64::max);
    body.iter().any(|part| far(part) <= bore + BORE_ROOM_MM)
}

/// How much thicker than its smallest bore a bar may be, mm.
const BORE_ROOM_MM: f64 = 0.5;

impl Shape {
    /// The shape of `tool`, set up as `entry` of the tool table; `None` where its holder is
    /// not known.
    #[must_use]
    pub fn of(tool: &Tool, entry: &ToolEntry) -> Option<Shape> {
        let kind = if tool.is_internal() {
            if !fits_its_smallest_bore(tool) {
                return None;
            }
            ShapeKind::Boring {
                insert: Under::innermost(&[tool.insert_outline()?]),
                tool: Box::new(tool.clone()),
            }
        } else {
            let holder = Under::innermost(&tool.holder_parts());
            if holder.r.is_empty() {
                return None;
            }
            match &tool.kind {
                ToolKind::Drill { .. } | ToolKind::CentreDrill { .. } => {
                    let g = tool.geometry().ok()?;
                    ShapeKind::Drill {
                        radius: g.width * 0.5,
                        half_point: g.entering_angle_deg.to_radians(),
                        holder,
                    }
                }
                _ => ShapeKind::Outside {
                    insert: Under::innermost(&[tool.insert_outline()?]),
                    holder,
                },
            }
        };
        Some(Shape {
            number: entry.number,
            offset: to_centre(entry)?,
            kind,
        })
    }

    /// The shapes of the tools in the `table` that one of IntuiCAM's sets knows.
    #[must_use]
    pub fn of_table(table: &[ToolEntry]) -> Arc<Vec<Shape>> {
        static SETS: OnceLock<Vec<ToolLibrary>> = OnceLock::new();
        let sets = SETS.get_or_init(ToolLibrary::builtin);
        let known = |e: &ToolEntry| {
            sets.iter()
                .flat_map(|s| &s.tools)
                .filter(|t| t.number == e.number && same_name(&e.comment, &t.name))
                .find_map(|t| Shape::of(t, e))
        };
        Arc::new(table.iter().filter_map(known).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(number: u32, orientation: u8, comment: &str) -> ToolEntry {
        ToolEntry {
            number,
            pocket: None,
            x_offset: 0.0,
            z_offset: 0.0,
            x_wear: 0.0,
            z_wear: 0.0,
            nose_radius: 0.4,
            orientation: Some(orientation),
            comment: comment.into(),
        }
    }

    // Reference: LinuxCNC documentation, "Lathe User Information", "Tool Orientation":
    // position 2 is a turning tool that works towards the chuck, 3 a boring bar.
    #[test]
    fn the_nose_centre_lies_behind_the_programmed_point() {
        let at = |q| to_centre(&entry(1, q, ""));
        assert_eq!(at(2), Some(Zr::new(0.4, 0.4)));
        assert_eq!(at(3), Some(Zr::new(0.4, -0.4)));
        assert_eq!(at(9), Some(Zr::new(0.0, 0.0)));
        assert_eq!(at(6), None);
    }

    // Reference: IntuiCAM's tool sets: number and name say which tool it is.
    #[test]
    fn only_a_tool_of_that_number_and_name_has_a_shape() {
        let known = |n, name| Shape::of_table(&[entry(n, 2, name)]).len();
        assert_eq!(known(1, "SCLCR1212-06 right, turning"), 1);
        assert_eq!(known(2, "SCLCR1212-06 right, turning"), 0);
        assert_eq!(known(1, "my own tool"), 0);
        assert_eq!(known(1, ""), 0);
    }

    // Reference: closed form: the lower side of a triangle at the middle of its slices lies
    // on or above its lower corners, and a slice takes the lowest point in it.
    #[test]
    fn the_side_towards_the_axis_of_a_triangle() {
        let t = vec![Zr::new(0.0, 0.0), Zr::new(1.0, 1.0), Zr::new(0.0, 5.0)];
        let u = Under::innermost(&[t]);
        let r: Vec<f64> = u.at(Zr::new(0.0, 0.0)).map(|p| p.r).collect();
        for (i, r) in r.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let start = i as f64 * SLICE;
            assert!((r - start).abs() < 1e-9, "{i}: {r}");
        }
        assert_eq!(r.len(), 5);
    }
}
