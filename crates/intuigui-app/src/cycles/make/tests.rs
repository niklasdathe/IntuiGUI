//! The cycles compared with LinuxCNC's own on the same inputs, and with closed forms.
//!
//! The `.canon` files are what LinuxCNC's interpreter makes of the `.ngc` files beside them
//! (`tests/reference/cycles/SOURCE.md`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::f64::consts::PI;

use geo::Area;
use intuicam_cam::MoveKind;
use intuicam_tooling::builtin_materials;

use super::*;

const G71: &str = include_str!("../../../tests/reference/cycles/g71_g70_shoulder.canon");
const G76: &str = include_str!("../../../tests/reference/cycles/g76_m10.canon");
const G76_NGC: &str = include_str!("../../../tests/reference/cycles/g76_m10.ngc");
const G76_LEFT: &str = include_str!("../../../tests/reference/cycles/g76_m10_left.canon");
const G76_LEFT_NGC: &str = include_str!("../../../tests/reference/cycles/g76_m10_left.ngc");
const G83: &str = include_str!("../../../tests/reference/cycles/g83_peck.canon");

/// One straight move of the reference: whether it feeds, and where to.
fn canon(text: &str) -> Vec<(bool, Zr)> {
    text.lines()
        .filter_map(|l| {
            let (name, rest) = l.split_once('(')?;
            let feed = match name {
                "STRAIGHT_FEED" => true,
                "STRAIGHT_TRAVERSE" => false,
                _ => return None,
            };
            let v: Vec<f64> = rest
                .split(',')
                .map_while(|n| n.trim().parse().ok())
                .collect();
            Some((feed, Zr::new(v[2], v[0])))
        })
        .collect()
}

fn setup() -> Setup {
    let machines = MachineProfile::builtin();
    let sets = ToolLibrary::builtin();
    let steel = builtin_materials();
    Setup {
        material: steel[0].clone(),
        machine: by(machines, |m| m.id == "modulathe-v2"),
        tools: by(sets, |l| l.id == "paulimot-12mm-drills"),
        bar: 32.0,
        out: 60.0,
        front: 0.0,
    }
}

fn step(shape: Shape) -> Result<Step, String> {
    Ok(Step {
        shape,
        tool: None,
        numbers: Numbers::default(),
    })
}

/// The operations that turn Ø30 x 30 and in front of it Ø20 x 20.
pub(crate) fn turned_twice() -> Vec<Operation> {
    let turn = |diameter, length| step(Shape::Turn { diameter, length });
    let made = make(&setup(), &[turn(30.0, 30.0), turn(20.0, 20.0)]);
    made.plan.unwrap().operations.clone()
}

fn deep(shape: Shape, depth: f64) -> Result<Step, String> {
    let mut s = step(shape)?;
    s.numbers.depth = Some(depth);
    Ok(s)
}

fn m10(length: f64) -> Shape {
    Shape::Thread {
        thread: MetricThread::parse("M10", false).unwrap(),
        length,
    }
}

/// Feed moves of the operations of a plan, in order.
fn feeds(ops: &[Operation]) -> Vec<(Zr, Zr)> {
    let all = ops.iter().flat_map(|o| o.path.segments());
    all.filter(|(_, m)| matches!(m.kind, MoveKind::Feed { .. }))
        .map(|(from, m)| (from, m.to))
        .collect()
}

/// Volume of what stands, by Pappus: each ring's area times the way of its centroid.
fn volume(m: &Region) -> f64 {
    use geo::Centroid;
    m.0.iter()
        .map(|p| p.unsigned_area() * 2.0 * PI * p.centroid().unwrap().y())
        .sum()
}

/// In front of the jaws only.
fn in_front(plan: &Plan) -> Region {
    let left = plan.remaining_material();
    left.intersection(&rect(plan.workpiece.chuck_face, 1e3, 0.0, 1e3))
}

fn ok(made: &Made) -> &Plan {
    assert_eq!(made.problem, None);
    assert!(made.critical.is_empty(), "{:?}", made.critical);
    assert_eq!(made.files.len(), 2);
    made.plan.as_ref().unwrap()
}

// Reference: LinuxCNC's G71 (roughing) and G70 (finishing) on the same shoulder, Ø20 x 20
// from a Ø32 bar, D 0.2, I 2.9. The interpreter moves a point; our tool has a nose, whose
// lowest point is compared.
#[test]
fn turning_cuts_at_the_diameters_of_g71_and_g70() {
    let shape = Shape::Turn {
        diameter: 20.0,
        length: 20.0,
    };
    let made = make(&setup(), &[deep(shape, 2.9)]);
    let plan = ok(&made);
    let rn = plan.operations[0].nose_radius;
    let along = |v: &[(Zr, Zr)], less: f64| -> Vec<f64> {
        let v = v
            .iter()
            .filter(|(a, b)| a.z - b.z > 5.0 && (a.r - b.r).abs() < 1e-9);
        v.map(|(_, b)| b.r - less).collect()
    };
    let ours = feeds(&plan.operations);
    let theirs: Vec<(Zr, Zr)> = canon(G71)
        .windows(2)
        .filter(|w| w[1].0)
        .map(|w| (w[0].1, w[1].1))
        .collect();
    let (a, mut b) = (along(&ours, rn), along(&theirs, 0.0));
    // G71 first runs along the bar's own surface and cuts nothing there
    assert!((b.remove(0) - 16.0).abs() < 1e-9);
    assert_eq!(a.len(), b.len(), "{a:?} {b:?}");
    for (a, b) in a.iter().zip(&b) {
        assert!((a - b).abs() < 1e-9, "{a} {b}");
    }
    // the finished shoulder stands at the same place
    let ends = |v: &[(Zr, Zr)]| v.iter().map(|(_, b)| b.z).fold(0.0, f64::min);
    assert!((ends(&ours) - rn - ends(&theirs)).abs() < 1e-9);
}

// Reference: closed form. The cylinder turned off, less the ring a round nose leaves in the
// corner of the shoulder: area rε²(1 − π/4) on the radius r + rε(1 − (10 − 3π)/(12 − 3π))
// (Pappus; centroid of the corner between a square and its inscribed quarter circle).
#[test]
fn turning_leaves_the_volume_of_the_part() {
    let shape = Shape::Turn {
        diameter: 20.0,
        length: 20.0,
    };
    let s = setup();
    let made = make(&s, &[step(shape)]);
    let plan = ok(&made);
    let rn = plan.operations[0].nose_radius;
    let whole = PI * (100.0 * 20.0 + 256.0 * (s.out - 20.0));
    // distance of the corner's centroid from the corner itself
    let c = rn * (10.0 - 3.0 * PI) / (12.0 - 3.0 * PI);
    let corner = rn * rn * (1.0 - PI / 4.0) * 2.0 * PI * (10.0 + c);
    let got = volume(&in_front(plan));
    // the nose is a polygon that reaches out of its circle by 0.5 µm at most, along the
    // cylinder and the shoulder
    let reach = intuicam_cam::shape::ARC_TOLERANCE;
    let slack = reach * (2.0 * PI * 10.0 * 20.0 + PI * (256.0 - 100.0));
    assert!(
        (got - whole - corner).abs() < slack,
        "{got} {whole} {corner}"
    );
}

// Reference: LinuxCNC's G76 for M10 x 15 with the words of the program made here. The words
// themselves: P the pitch and the crest Ø9.85 (the middle between 9.732 and
// 9.968) of ISO 965-1; K the depth h3 of DIN 13-1 on the diameter, as far off as crest and pitch
// diameter are from the largest thread: 1.8403 - 0.118 + 0.066, half of Td and of Td2(6).
#[test]
fn threading_makes_the_passes_of_g76() {
    let turn = Shape::Turn {
        diameter: 9.85,
        length: 18.0,
    };
    let made = make(&setup(), &[step(turn), step(m10(15.0))]);
    let plan = ok(&made);
    let word = |t: &str| {
        t.lines()
            .find(|l| l.starts_with("G76"))
            .unwrap()
            .to_string()
    };
    // (E and L, no taper, are what LinuxCNC takes without them)
    assert_eq!(word(&made.files[0].1), word(G76_NGC));
    let op = plan.operations.last().unwrap();
    let cycle = op.thread.unwrap();
    assert!((2.0 * cycle.root_r() - 2.0 * op.nose_radius - 8.0617).abs() < 2e-4);
    let ours: Vec<Zr> = op
        .path
        .segments()
        .filter(|(_, m)| matches!(m.kind, MoveKind::Thread { .. }))
        .map(|(_, m)| Zr::new(m.to.z - op.nose_radius, m.to.r - op.nose_radius))
        .collect();
    let theirs: Vec<Zr> = canon(G76).iter().filter(|m| m.0).map(|m| m.1).collect();
    assert_eq!(ours.len(), theirs.len());
    for (a, b) in ours.iter().zip(&theirs) {
        // the words are written to 0.1 µm on the diameter
        assert!(a.distance(*b) < 3e-4, "{a:?} {b:?}");
    }
}

// Reference: LinuxCNC's G83, 30 deep, 12.75 each time: where the drill turns back.
#[test]
fn drilling_turns_back_where_g83_does() {
    let mut s = step(Shape::Drill { depth: 30.0 }).unwrap();
    s.tool = drill(&setup(), 8.5);
    assert!(s.tool.is_some());
    let made = make(&setup(), &[Ok(s)]);
    let ours: Vec<f64> = feeds(&ok(&made).operations).iter().map(|m| m.1.z).collect();
    let theirs: Vec<f64> = canon(G83).iter().filter(|m| m.0).map(|m| m.1.z).collect();
    assert_eq!(ours.len(), theirs.len(), "{ours:?} {theirs:?}");
    for (a, b) in ours.iter().zip(&theirs) {
        assert!((a - b).abs() < 1e-9);
    }
}

fn drill(s: &Setup, d: f64) -> Option<String> {
    let all = s.tools.tools.iter();
    all.filter(
        |t| matches!(t.kind, ToolKind::Drill { diameter, .. } if (diameter - d).abs() < 1e-9),
    )
    .map(|t| t.id.clone())
    .next()
}

// Reference: ISO 965-1, crest diameter tolerances of class 6 as tabulated there and in the
// free tables of thread makers: Td(6) 236 µm for pitch 1.5, 335 µm for 2.5; TD1(6) 300 µm for
// 1.5, 450 µm for 2.5, 180 µm for 0.7 (the tables round to a preferred number).
#[test]
fn crest_tolerances_are_those_of_iso_965() {
    for (name, inside, um) in [
        ("M10", false, 236.0),
        ("M20", false, 335.0),
        ("M10", true, 300.0),
        ("M20", true, 450.0),
        ("M4", true, 180.0),
    ] {
        let t = MetricThread::parse(name, inside).unwrap();
        let [smallest, largest] = t.crest_limits().unwrap();
        let got = 1000.0 * (largest - smallest);
        assert!((got - um).abs() < 0.03 * um, "{name} {inside}: {got}");
    }
}

// Reference: closed forms (Pappus) of a turned, bored, chamfered, grooved, threaded part; the
// thread is left out of the volume, IntuiCAM draws it as its cylinder.
#[test]
fn a_whole_part_is_what_was_asked() {
    let mut s = setup();
    s.front = 1.0;
    s.out = 61.0;
    let steps = [
        step(Shape::Face),
        step(Shape::Turn {
            diameter: 20.0,
            length: 40.0,
        }),
        step(Shape::Turn {
            diameter: 9.85,
            length: 18.0,
        }),
        step(Shape::Chamfer {
            inside: false,
            size: 1.0,
            at: 0.0,
        }),
        step(Shape::Groove {
            inside: false,
            diameter: 14.0,
            from: 25.0,
            width: 4.0,
        }),
        step(m10(15.0)),
        step(Shape::PartOff { length: 35.0 }),
    ];
    let made = make(&s, &steps);
    let plan = ok(&made);
    assert_eq!(made.used.len(), steps.len());
    // no operation cuts more than was asked, nothing is hit
    let v = &plan.verification;
    assert!(
        v.gouge_depth < 1e-3 && v.rapid_collision_depth < 1e-3,
        "{v:?}"
    );
    assert!(v.holder_collision_depth < 1e-3 && v.fixture_collision_depth < 1e-3);
    let ring = |z: f64, r: f64| PI * r * r * z;
    let r = 4.925;
    // frustum of the chamfer
    let tip = PI / 3.0 * (r * r + r * (r - 1.0) + (r - 1.0) * (r - 1.0));
    let want = tip + ring(17.0, r) + ring(7.0, 10.0) + ring(4.0, 7.0) + ring(6.0, 10.0);
    let part = Plan::part_volume(plan);
    assert!((part - want).abs() < 1e-6 * want, "{part} {want}");
}

/// The part's volume as asked, from the section the plan was given.
trait PartVolume {
    fn part_volume(plan: &Plan) -> f64;
}

impl PartVolume for Plan {
    fn part_volume(plan: &Plan) -> f64 {
        volume(&plan.workpiece.part())
    }
}

fn bench() -> Setup {
    let mut s = setup();
    s.machine = by(MachineProfile::builtin(), |m| m.id == "bench-linuxcnc");
    s.tools = by(ToolLibrary::builtin(), |l| l.id == "generic-25mm");
    s.bar = 40.0;
    s.out = 50.0;
    s
}

fn by<T>(all: Vec<T>, is: impl Fn(&T) -> bool) -> T {
    all.into_iter().find(is).unwrap()
}

fn m24(length: f64) -> Shape {
    Shape::Thread {
        thread: MetricThread::parse("M24x1.5", true).unwrap(),
        length,
    }
}

// Reference: closed forms. D1 = D − 5/4·H of ISO 68-1 for the bore; the volumes of the hole, a
// drill's cone (118°) and the chamfer's frustum. The tools stay off the wall on their way.
#[test]
fn an_inside_thread_goes_in_and_comes_out_of_its_hole() {
    let s = bench();
    let mut d = step(Shape::Drill { depth: 30.0 }).unwrap();
    d.tool = drill(&s, 20.0);
    let d1 = 24.0 - 1.25 * (3f64.sqrt() / 2.0 * 1.5);
    let steps = [
        Ok(d),
        step(Shape::Bore {
            diameter: 22.526,
            depth: 20.0,
        }),
        step(Shape::Chamfer {
            inside: true,
            size: 1.0,
            at: 0.0,
        }),
        step(m24(15.0)),
    ];
    // and half of TD1(6) = 300 µm (ISO 965-1): the middle of its zone
    assert!((22.526 - 0.15 - d1).abs() < 1e-3);
    let made = make(&s, &steps);
    let plan = ok(&made);
    let v = &plan.verification;
    assert!(
        v.gouge_depth < 1e-3 && v.rapid_collision_depth < 1e-3,
        "{v:?}"
    );
    let r = 11.263;
    let cone = 10.0 / 59f64.to_radians().tan();
    let hole = PI * r * r * 20.0
        + PI * 100.0 * (10.0 - cone)
        + PI * 100.0 * cone / 3.0
        // beyond the wall, the ring of the chamfer: ½·1·1 on the radius r + ⅓
        + PI * (r + 1.0 / 3.0);
    let want = PI * 400.0 * 50.0 - hole;
    let got = Plan::part_volume(plan);
    assert!((got - want).abs() < 1e-6 * want, "{got} {want}");
}

// Reference: ISO 965-1, es = −32 µm and Td(6) = 236 µm of M10-6g: the middle of the
// thread's outside is 9.85, not 10.
#[test]
fn the_outside_of_a_thread_is_put_right() {
    let turn = |diameter| {
        step(Shape::Turn {
            diameter,
            length: 18.0,
        })
    };
    let made = make(&setup(), &[turn(10.0), step(m10(15.0))]);
    let p = made.problem.unwrap();
    assert_eq!(p.step, Some(1));
    assert_eq!(
        p.fix,
        Some(Fix::Diameter {
            step: 0,
            diameter: 9.85
        })
    );
    assert!(made.files.is_empty());
    // the plan up to there can still be looked at
    assert!(made.plan.unwrap().operations.len() == 2);

    // on the bare bar, a turning step is missing
    let made = make(&setup(), &[step(m10(15.0))]);
    let Some(Fix::Insert { before: 0, shape }) = made.problem.unwrap().fix else {
        panic!("no step offered")
    };
    ok(&make(&setup(), &[step(shape), step(m10(15.0))]));
}

// Reference: closed form, the 60° flank (ISO 68-1): at the crest an insert h3 deep reaches
// (h3 + rε)·tan 30° past the middle of its nose. Beside a shoulder its holder counts too, as
// drawn in IntuiCAM's set.
#[test]
fn a_thread_keeps_off_the_shoulder_behind_it() {
    let turned = |length| {
        step(Shape::Turn {
            diameter: 9.85,
            length,
        })
    };
    let mut s = setup();
    let made = make(&s, &[turned(15.5), step(m10(15.0))]);
    let p = made.problem.unwrap();
    assert!(p.text.contains("shoulder"), "{}", p.text);
    // as far away as it asks for, nothing is touched
    let Some(room) = p.text.split(' ').find_map(|w| w.parse::<f64>().ok()) else {
        panic!("{}", p.text)
    };
    ok(&make(&s, &[turned(15.0 + room), step(m10(15.0))]));

    // without a shoulder only the flank counts
    s.bar = 9.85;
    let made = make(&s, &[step(m10(15.0))]);
    let zone = ok(&made).thread_zones[0];
    let flank = (0.89415 + 0.05) * 30f64.to_radians().tan();
    // (IntuiCAM draws the insert's edges 2° further open)
    assert!((-15.0 - zone[0] - flank).abs() < 0.04, "{zone:?} {flank}");
}

fn left(name: &str, inside: bool, length: f64) -> Shape {
    let thread = MetricThread::parse(name, inside).unwrap();
    assert!(thread.left_hand);
    Shape::Thread { thread, length }
}

// Reference: LinuxCNC's G76 for the words of the program made here, whose Z lies in front of
// where it starts. ISO 6983 / ISO 841: M03 turns so that a right-hand screw goes into the bar,
// so a cut away from the chuck is a left-hand thread. ISO 965-1 writes it M10-6g-LH.
#[test]
fn a_left_hand_thread_makes_the_passes_of_g76_towards_the_front() {
    let turn = step(Shape::Turn {
        diameter: 9.85,
        length: 24.0,
    });
    let thread = left("M10-LH", false, 10.0);
    // the groove it starts in is offered
    let made = make(&setup(), &[turn.clone(), step(thread)]);
    let Some(Fix::Insert { before: 1, shape }) = made.problem.unwrap().fix else {
        panic!("no groove offered")
    };
    let made = make(&setup(), &[turn, step(shape), step(thread)]);
    let plan = ok(&made);
    let program = &made.files[0].1;
    if let Ok(to) = std::env::var("INTUIGUI_WRITE_G76") {
        std::fs::write(to, program).unwrap();
    }
    let word = |t: &str| {
        let l = t.lines().find(|l| l.starts_with("G76"));
        l.unwrap().to_string()
    };
    assert_eq!(word(program), word(G76_LEFT_NGC));
    assert!(program.contains("M10-6g-LH"), "{program}");
    assert!(program.contains("M03") && !program.contains("M04"));
    let v = &plan.verification;
    assert!(v.rapid_collision_depth < 1e-3 && v.gouge_depth < 1e-3);
    let op = plan.operations.last().unwrap();
    let ours: Vec<(Zr, Zr)> = op
        .path
        .segments()
        .filter(|(_, m)| matches!(m.kind, MoveKind::Thread { .. }))
        .map(|(from, m)| (from, m.to))
        .collect();
    let theirs: Vec<(Zr, Zr)> = canon(G76_LEFT)
        .windows(2)
        .filter(|w| w[1].0)
        .map(|w| (w[0].1, w[1].1))
        .collect();
    assert_eq!(ours.len(), theirs.len());
    let tip = |q: Zr| Zr::new(q.z - op.nose_radius, q.r - op.nose_radius);
    for ((a, b), (c, d)) in ours.iter().zip(&theirs) {
        assert!(b.z > a.z, "towards the front");
        assert!(tip(*a).distance(*c) < 6e-4 && tip(*b).distance(*d) < 6e-4);
    }
}

// Reference: closed forms (Pappus) of the bore and the grooves; ISO 68-1 for the thread's
// root, which is D. The blade enters and leaves along the hole: no rapid touches its wall.
#[test]
fn a_left_hand_thread_inside_starts_in_an_inside_groove() {
    let s = bench();
    let mut d = step(Shape::Drill { depth: 42.0 }).unwrap();
    d.tool = drill(&s, 20.0);
    let bore = step(Shape::Bore {
        diameter: 22.526,
        depth: 30.0,
    });
    let thread = left("M24x1.5-LH", true, 12.0);
    let before = [Ok(d), bore];
    let made = make(&s, &[&before[..], &[step(thread)]].concat());
    let Some(Fix::Insert { shape, .. }) = made.problem.unwrap().fix else {
        panic!("no groove offered")
    };
    let Shape::Groove {
        inside: true,
        diameter,
        width,
        ..
    } = shape
    else {
        panic!("{shape:?}")
    };
    assert!(diameter > 24.0);
    let without = Plan::part_volume(ok(&make(&s, &before)));
    let made = make(&s, &[&before[..], &[step(shape), step(thread)]].concat());
    let plan = ok(&made);
    let v = &plan.verification;
    assert!(
        v.gouge_depth < 1e-3 && v.rapid_collision_depth < 1e-3,
        "{v:?}"
    );
    let ring = PI / 4.0 * (diameter * diameter - 22.526 * 22.526) * width;
    let got = without - Plan::part_volume(plan);
    assert!((got - ring).abs() < 1e-6 * ring, "{got} {ring}");
    // and it is cut, but for the blade's round corners: (1 − π/4)·r² each, at the floor
    let cut = make(&s, &[&before[..], &[step(shape)]].concat());
    let left = volume(&in_front(ok(&cut))) - Plan::part_volume(ok(&cut));
    let bare = make(&s, &before);
    let bare = volume(&in_front(ok(&bare))) - Plan::part_volume(ok(&bare));
    let corners = 2.0 * (1.0 - PI / 4.0) * 0.2 * 0.2 * PI * diameter;
    // the blade's outline reaches out of its true corner by 0.5 µm at most, along the floor and
    // the walls
    let walls = PI / 2.0 * (diameter * diameter - 22.526 * 22.526);
    let slack = intuicam_cam::shape::ARC_TOLERANCE * (PI * diameter * width + walls);
    assert!(
        (left - bare - corners).abs() < slack,
        "{left} {bare} {corners} {slack}"
    );
}

/// A bush on the Intui lathe with its own tools: drilled Ø10.2, bored to `bore` 30 deep, a groove
/// Ø`floor` x 1.1 that starts at `from`.
fn bush(bore: f64, floor: f64, from: f64) -> Made {
    let s = bush_setup();
    let [drilled, bored] = bush_hole(&s, bore);
    let groove = step(Shape::Groove {
        inside: true,
        diameter: floor,
        from,
        width: 1.1,
    });
    make(&s, &[drilled, bored, groove])
}

fn bush_setup() -> Setup {
    let mut s = setup();
    s.machine = by(MachineProfile::builtin(), |m| m.id == "intui-lathe");
    s.tools = by(ToolLibrary::builtin(), |l| l.id == "intui-standard");
    s.bar = 30.0;
    s
}

fn bush_hole(s: &Setup, diameter: f64) -> [Result<Step, String>; 2] {
    let mut d = step(Shape::Drill { depth: 38.0 }).unwrap();
    d.tool = drill(s, 10.2);
    let depth = 30.0;
    [Ok(d), step(Shape::Bore { diameter, depth })]
}

// References: DIN 472 (retaining rings for bores), size 16: groove Ø16.8 x 1.1, as IntuiCAM's
// `inside_groove` has it from makers' tables (the standard's text is **unverified**); Pappus for
// the volume, less the round corners of the blade, 0.1 mm in its maker's data.
#[test]
fn the_intui_set_cuts_a_retaining_ring_groove() {
    let made = bush(16.0, 16.8, 10.0);
    let plan = ok(&made);
    let op = plan.operations.last().unwrap();
    assert_eq!(op.tool_id, "is-groove-in");
    let v = &plan.verification;
    assert!(
        v.gouge_depth < 1e-3 && v.rapid_collision_depth < 1e-3 && v.holder_collision_depth < 1e-3,
        "{v:?}"
    );
    let left = volume(&in_front(plan)) - Plan::part_volume(plan);
    let ring = PI / 4.0 * (16.8 * 16.8 - 256.0) * 1.1;
    // what the drill and the bore leave stays the same without the groove
    let s = bush_setup();
    let hole = make(&s, &bush_hole(&s, 16.0));
    let bare = volume(&in_front(ok(&hole))) - Plan::part_volume(ok(&hole));
    let corners = 2.0 * (1.0 - PI / 4.0) * 0.1 * 0.1 * PI * 16.8;
    assert!((left - bare - corners).abs() < 0.01 * ring, "{left} {bare}");
}

// Reference: IntuiLATHE's tool set (`mechanics/params/tools.yaml`): the 10.2 mm drill makes the hole
// for the boring bar, whose smallest hole is Ø10; so the bar has 0.2 mm to lift off the wall.
#[test]
fn the_intui_bar_bores_the_hole_of_the_intui_drill() {
    let s = bush_setup();
    let made = make(&s, &bush_hole(&s, 12.0));
    let plan = ok(&made);
    let mut n = 0;
    for o in &plan.operations[1..] {
        let nose = by(s.tools.tools.clone(), |t| t.id == o.tool_id).nose_radius();
        let inner = o.path.segments().filter(|(_, m)| m.to.z < 0.0);
        for (_, m) in inner {
            assert!(m.to.r + nose >= 5.1 - 0.2 - 1e-9, "{:?}", m.to);
            n += 1;
        }
    }
    assert!(n > 0);
}

// Reference: the grooving bar in its maker's data (IntuiLATHE `mechanics/params/tools.yaml`): 22 mm of
// reach, grooves up to 1.7 mm deep.
#[test]
fn an_inside_groove_beyond_the_reach_of_its_bar_is_said() {
    ok(&bush(16.0, 16.8, 20.8));
    let says = |made: Made| made.problem.unwrap().text;
    assert_eq!(
        says(bush(16.0, 16.8, 21.0)),
        "This tool reaches 22 mm into the hole, the groove ends at 22.1 mm."
    );
    assert!(says(bush(16.0, 19.6, 10.0)).contains("this blade reaches 1.7 mm"));
}

// Reference: IS 2473:1975 clause 2.1 (the sizes ISO 6411 gives form A) for A2.5: Ø2.5, cone of
// 60° up to Ø5.3, 4.6 deep; the pilot's point of 118°.
#[test]
fn a_centre_hole_has_the_sizes_of_its_standard() {
    let mut s = setup();
    s.front = 1.0;
    let mut centre = step(Shape::Centre).unwrap();
    let all = s.tools.tools.iter();
    let a25 = all.filter(|t| {
        matches!(t.kind, ToolKind::CentreDrill { hole, .. } if (hole.pilot_diameter - 2.5).abs() < 1e-9)
    });
    centre.tool = a25.map(|t| t.id.clone()).next();
    assert!(centre.tool.is_some());
    let mut hole = step(Shape::Drill { depth: 20.0 }).unwrap();
    hole.tool = drill(&s, 8.5);
    let made = make(&s, &[step(Shape::Face), Ok(centre.clone())]);
    let plan = ok(&made);
    let (r, big) = (1.25, 2.65);
    let cone = (big - r) / 30f64.to_radians().tan();
    let point = r / 59f64.to_radians().tan();
    let want = PI / 3.0 * cone * (big * big + big * r + r * r)
        + PI * r * r * (4.6 - cone - point)
        + PI / 3.0 * r * r * point;
    let whole = PI * 256.0 * (s.out - s.front);
    let got = whole - volume(&in_front(plan));
    assert!((got - want).abs() < 2e-3 * want, "{got} {want}");
    // a drill follows it
    ok(&make(&s, &[step(Shape::Face), Ok(centre), Ok(hole)]));
}

// Regression tests from here on: what the page says is our choice, no outside reference.
#[test]
fn what_cannot_be_made_is_said_at_its_step() {
    let s = setup();
    let says = |steps: &[Result<Step, String>], at: usize, what: &str| {
        let made = make(&s, steps);
        let p = made.problem.unwrap();
        assert_eq!(p.step, Some(at), "{}", p.text);
        assert!(p.text.contains(what), "{}", p.text);
        assert!(made.files.is_empty());
    };
    let bore = Shape::Bore {
        diameter: 20.0,
        depth: 10.0,
    };
    says(&[step(Shape::Face)], 0, "nothing to face");
    says(&[step(bore)], 0, "Drill one");
    says(&[step(Shape::PartOff { length: 30.0 })], 0, "blade reaches");
    says(&[step(Shape::Drill { depth: 58.0 })], 0, "jaws");
    says(
        &[step(Shape::Centre), step(Shape::Centre)],
        1,
        "already is a hole",
    );
    let groove = Shape::Groove {
        inside: true,
        diameter: 20.0,
        from: 5.0,
        width: 4.0,
    };
    // the Paulimot set has no tool for it
    says(&[step(groove)], 0, "grooves in a hole");
    let made = make(&bench(), &[step(groove)]);
    assert!(made.problem.unwrap().text.contains("There is no hole"));
    says(&[Err("Type the depth.".into())], 0, "Type the depth");
    let turn = |diameter, length| step(Shape::Turn { diameter, length });
    says(&[turn(20.0, 20.0), turn(25.0, 10.0)], 1, "already is Ø20");
    let off = step(Shape::PartOff { length: 20.0 });
    let after = [turn(15.0, 30.0), off, turn(10.0, 10.0)];
    says(&after, 2, "off already");
}

#[test]
fn a_bar_that_does_not_fit_is_said() {
    let mut s = setup();
    s.bar = 300.0;
    let p = make(&s, &[step(Shape::Face)]).problem.unwrap();
    assert_eq!(p.step, None);
}
