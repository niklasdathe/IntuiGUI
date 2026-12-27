//! The bores of a scanned part, as a person states them: in up to [`MOST`] steps, each from the
//! front or from the back (issue #204). The scanner sees the outside only.

use intuicam_project::hollow::Bore;

use crate::scan::{mm, number};

/// Steps that can be typed. Our own choice: more would push the buttons off a 720 px panel.
pub(crate) const MOST: usize = 3;

/// One diameter of the bore, as typed.
#[derive(Debug, Clone, Default)]
pub(crate) struct Step {
    pub diameter: String,
    /// Depth from the end it opens at; none goes on to the other end, or to the steps from
    /// there.
    pub depth: String,
    /// Whether it starts at the back end.
    pub back: bool,
}

/// The steps of one end, the shallowest first: diameter and depth. `None` where a number is
/// missing or two steps are as deep as each other.
fn side(steps: &[Step], back: bool) -> Option<Vec<(f64, Option<f64>)>> {
    let positive = |t: &str| number(t).filter(|v| *v > 0.0);
    let mut out = Vec::new();
    for s in steps.iter().filter(|s| s.back == back) {
        let depth = match s.depth.trim() {
            "" => None,
            t => Some(positive(t)?),
        };
        out.push((positive(&s.diameter)?, depth));
    }
    let key = |d: Option<f64>| d.unwrap_or(f64::INFINITY);
    out.sort_by(|a, b| key(a.1).total_cmp(&key(b.1)));
    out.windows(2)
        .all(|w| key(w[0].1) < key(w[1].1))
        .then_some(out)
}

/// The bores the steps make in a part `length` long, front to back. `None` while something is
/// missing.
pub(crate) fn bores(steps: &[Step], length: Option<f64>) -> Option<Vec<Bore>> {
    let front = side(steps, false)?;
    let back = side(steps, true)?;
    let open = |s: &[(f64, Option<f64>)]| s.iter().any(|(_, d)| d.is_none());
    if steps.is_empty() || open(&front) && open(&back) {
        return None;
    }
    let length = if back.is_empty() { None } else { Some(length?) };
    let deepest = |s: &[(f64, Option<f64>)]| s.iter().filter_map(|(_, d)| *d).fold(0.0, f64::max);
    // where the steps from the back begin, and where those from the front end
    let from_back = length.map(|l| deepest(&back) - l);
    let from_front = -deepest(&front);

    let mut out = Vec::new();
    let mut at = 0.0;
    for (diameter, depth) in front {
        let z_back = depth.map(|d| -d).or(from_back);
        out.push(Bore {
            diameter,
            z_front: at,
            z_back,
        });
        at = z_back.unwrap_or(at);
    }
    if let Some(l) = length {
        let mut at = -l;
        let mut rest = Vec::new();
        for (diameter, depth) in back {
            let z_front = depth.map_or(from_front, |d| d - l);
            rest.push(Bore {
                diameter,
                z_front,
                z_back: Some(at),
            });
            at = z_front;
        }
        out.extend(rest.into_iter().rev());
    }
    Some(out)
}

/// The steps to type for `bores`, front to back, in a part `length` long.
pub(crate) fn steps(bores: &[Bore], length: Option<f64>) -> Vec<Step> {
    let mut at = Some(0.0);
    bores
        .iter()
        .map(|b| {
            // a step from the front begins where the one before it ends
            let front = at.is_some_and(|z: f64| (z - b.z_front).abs() < 1e-6);
            at = if front { b.z_back } else { None };
            let depth = if front {
                b.z_back.map(|z| -z)
            } else {
                length.map(|l| l + b.z_front)
            };
            Step {
                diameter: mm(b.diameter),
                depth: depth.map_or_else(String::new, mm),
                back: !front,
            }
        })
        .collect()
}

/// The walls between the bores and at their ends, as lines `(z, r)`, in a part whose back end
/// is drawn at `back`.
pub(crate) fn walls(bores: &[Bore], back: f64) -> Vec<[(f64, f64); 2]> {
    let end = |b: &Bore| b.z_back.unwrap_or(back).max(back);
    // the radius just in front of or behind `z`
    let radius = |z: f64| {
        bores
            .iter()
            .filter(|b| z < b.z_front && z > end(b))
            .map(|b| b.diameter / 2.0)
            .fold(0.0, f64::max)
    };
    let mut out = Vec::new();
    for b in bores {
        let r = b.diameter / 2.0;
        out.push([(b.z_front, r), (end(b), r)]);
        for (z, beyond) in [(b.z_front, 1e-6), (end(b), -1e-6)] {
            if z < -1e-6 && z > back + 1e-6 {
                out.push([(z, r), (z, radius(z + beyond))]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(diameter: &str, depth: &str, back: bool) -> Step {
        Step {
            diameter: diameter.into(),
            depth: depth.into(),
            back,
        }
    }

    fn volume(bores: &[Bore], back: f64) -> f64 {
        bores
            .iter()
            .map(|b| {
                let length = b.z_front - b.z_back.unwrap_or(back);
                std::f64::consts::PI / 4.0 * b.diameter * b.diameter * length
            })
            .sum()
    }

    // Reference: closed form, the volume of cylinders end to end: a part 75 long with Ø14 x 20
    // and Ø10 x 40 from the front, and Ø12 x 15 from the back, whichever order they are typed.
    #[test]
    fn steps_from_both_ends_have_the_volume_of_their_cylinders() {
        let typed = [
            step("10", "40", false),
            step("12", "15", true),
            step("14", "20", false),
        ];
        let b = bores(&typed, Some(75.0)).unwrap_or_default();
        let quarter = std::f64::consts::PI / 4.0;
        let want = quarter * (196.0 * 20.0 + 100.0 * 20.0 + 144.0 * 15.0);
        assert!((volume(&b, -75.0) - want).abs() < 1e-9, "{b:?}");

        // without a depth the narrow one goes on to the steps from the back
        let typed = [step("10", "", false), step("12", "15", true)];
        let b = bores(&typed, Some(75.0)).unwrap_or_default();
        let want = quarter * (100.0 * 60.0 + 144.0 * 15.0);
        assert!((volume(&b, -75.0) - want).abs() < 1e-9, "{b:?}");
    }

    // No outside reference: what was saved comes back as the same bores (regression).
    #[test]
    fn saved_bores_come_back_as_steps() {
        for typed in [
            vec![step("10", "", false)],
            vec![step("14", "20", false), step("10", "", false)],
            vec![step("12", "15", true), step("9", "30", true)],
            vec![step("14", "20", false), step("12", "15", true)],
            vec![step("10", "", false), step("12", "15", true)],
        ] {
            let b = bores(&typed, Some(75.0)).unwrap_or_default();
            assert!(!b.is_empty());
            assert_eq!(bores(&steps(&b, Some(75.0)), Some(75.0)), Some(b));
        }
    }

    // No outside reference: nothing is assumed about a bore half typed (regression).
    #[test]
    fn a_step_half_typed_is_no_bore() {
        for typed in [
            vec![],
            vec![step("", "20", false)],
            vec![step("10", "x", false)],
            vec![step("14", "20", false), step("10", "20", false)],
            vec![step("14", "", false), step("10", "", true)],
        ] {
            assert_eq!(bores(&typed, Some(75.0)), None, "{typed:?}");
        }
        assert_eq!(bores(&[step("12", "15", true)], None), None);
    }
}
