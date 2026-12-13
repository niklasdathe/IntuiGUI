//! The toolpath the program page draws equals LinuxCNC's canonical moves (roadmap 2.3).
//!
//! Reference: LinuxCNC's standalone interpreter `rs274` (LinuxCNC f6d2c4e), run on the
//! same programs with the ModuLathe v2 ini through `linuxcnc-lathe-sim`'s
//! `runner/trace_check.py run_rs274`; the canonical calls are recorded in
//! `tests/reference/backplot/` (`record.py`, `SOURCE.md`). The call format is that of
//! the RS274/NGC canonical machining functions (NIST IR 6556, Kramer, Proctor, Messina
//! 2000, §4): `STRAIGHT_TRAVERSE(x, y, z, ...)`, `STRAIGHT_FEED(x, y, z, ...)` and, in
//! the XZ plane, `ARC_FEED(z_end, x_end, z_centre, x_centre, rotation, ...)` with
//! rotation > 0 counter-clockwise; X is a radius. Roadmap 2.3 asks for every move
//! within 1 µm.

use std::path::{Path, PathBuf};

use intuicam_nc::MotionKind;
use intuigui_app::backplot::Backplot;

/// Tolerance on every end point and arc centre, mm (roadmap 2.3).
const TOL: f64 = 0.001;

#[derive(Debug)]
enum Kind {
    Traverse,
    Feed,
    /// Centre (z, x) and rotation.
    Arc((f64, f64), i32),
}

#[derive(Debug)]
struct Canon {
    line: usize,
    from: (f64, f64),
    to: (f64, f64),
    kind: Kind,
}

fn nums(args: &str) -> Vec<f64> {
    args.split([',', ' '])
        .filter(|t| !t.is_empty())
        .filter_map(|t| t.parse().ok())
        .collect()
}

/// The moves of an rs274 canon file, in program coordinates (z, x radius), without
/// zero-length moves.
fn canon(text: &str) -> Vec<Canon> {
    let mut out = Vec::new();
    let mut at = (0.0, 0.0);
    for raw in text.lines() {
        let mut it = raw.split_whitespace();
        let (Some(_idx), Some(n)) = (it.next(), it.next()) else {
            continue;
        };
        let rest = raw[raw.find(n).unwrap_or(0) + n.len()..].trim();
        let (Some(open), Some(close)) = (rest.find('('), rest.rfind(')')) else {
            continue;
        };
        let name = &rest[..open];
        let v = nums(&rest[open + 1..close]);
        let line = n.trim_start_matches('N').parse().unwrap_or(0);
        let (to, kind) = match name {
            "STRAIGHT_TRAVERSE" => ((v[2], v[0]), Kind::Traverse),
            "STRAIGHT_FEED" => ((v[2], v[0]), Kind::Feed),
            "ARC_FEED" => ((v[0], v[1]), Kind::Arc((v[2], v[3]), v[4] as i32)),
            _ => continue,
        };
        let from = at;
        at = to;
        if (to.0 - from.0).hypot(to.1 - from.1) > 1e-9 {
            out.push(Canon {
                line,
                from,
                to,
                kind,
            });
        }
    }
    out
}

fn reference() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reference/backplot")
}

fn check(program: &Path, canon_file: &str) {
    let text = std::fs::read_to_string(program).unwrap_or_else(|e| panic!("{e}"));
    let want = canon(
        &std::fs::read_to_string(reference().join(canon_file)).unwrap_or_else(|e| panic!("{e}")),
    );
    let plot = Backplot::read(&text);
    let motions = plot.motions().unwrap_or_else(|e| panic!("{e}"));
    assert!(!want.is_empty());
    // The reader leaves the start position unknown at the program start and after a
    // tool change (the changer may move the tool): the first move there is a rapid of
    // no length to where rs274's move ends. Other moves of no length are not drawn.
    let mut got = Vec::new();
    for m in motions {
        let zero = (m.to.z - m.from.z).hypot(m.to.r - m.from.r) <= 1e-9;
        if zero {
            let next = want.get(got.len());
            let positions = matches!(m.kind, MotionKind::Rapid)
                && next.is_some_and(|c| {
                    c.line == m.line
                        && (m.to.z - c.to.0).abs() <= TOL
                        && (m.to.r - c.to.1).abs() <= TOL
                });
            if !positions {
                continue;
            }
        }
        got.push(m);
    }
    if got.len() != want.len() {
        for (m, c) in got.iter().zip(&want) {
            if m.line != c.line {
                eprintln!(
                    "first difference: reader line {} {:?}, rs274 line {} {:?}",
                    m.line, m.to, c.line, c.to
                );
                break;
            }
        }
    }
    assert_eq!(got.len(), want.len(), "number of moves");
    for (m, c) in got.iter().zip(&want) {
        let ctx = format!("line {}: {m:?} vs {c:?}", m.line);
        assert_eq!(m.line, c.line, "{ctx}");
        assert!(
            (m.to.z - c.to.0).abs() <= TOL && (m.to.r - c.to.1).abs() <= TOL,
            "{ctx}"
        );
        match (&m.kind, &c.kind) {
            (MotionKind::Rapid, Kind::Traverse) => {}
            (MotionKind::Linear { .. }, Kind::Feed) => {}
            (
                MotionKind::Arc {
                    clockwise, centre, ..
                },
                Kind::Arc((cz, cx), rot),
            ) => {
                assert!(
                    (centre.z - cz).abs() <= TOL && (centre.r - cx).abs() <= TOL,
                    "{ctx}"
                );
                assert_eq!(*clockwise, *rot < 0, "{ctx}");
                // The drawn arc: its middle point is where rs274's arc is halfway.
                let a0 = (c.from.1 - cx).atan2(c.from.0 - cz);
                let a1 = (c.to.1 - cx).atan2(c.to.0 - cz);
                let tau = std::f64::consts::TAU;
                let sweep = if *rot > 0 {
                    (a1 - a0).rem_euclid(tau)
                } else {
                    -(a0 - a1).rem_euclid(tau)
                };
                let r = (c.from.0 - cz).hypot(c.from.1 - cx);
                let mid = (
                    cz + r * (a0 + sweep / 2.0).cos(),
                    cx + r * (a0 + sweep / 2.0).sin(),
                );
                let pts = Backplot::points(m);
                let drawn = pts
                    .iter()
                    .map(|p| (p.0 - mid.0).hypot(p.1 - mid.1))
                    .fold(f64::MAX, f64::min);
                // Drawn in steps of at most 3°: a vertex lies within half a step of the
                // middle along the arc.
                assert!(drawn <= r * 1.5f64.to_radians() + TOL, "{ctx}: {drawn}");
            }
            _ => panic!("{ctx}: kind differs"),
        }
    }
}

#[test]
fn turn_program_moves_equal_rs274() {
    check(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../intuigui-controller/tests/reference/conformance/turn.ngc"),
        "turn.canon",
    );
}

#[test]
fn intuicam_collar_shaft_moves_equal_rs274() {
    check(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/parts/collar_shaft.ngc"),
        "collar_shaft.canon",
    );
}
