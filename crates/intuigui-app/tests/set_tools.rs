//! Setting all tools with test cuts, driven like an operator would on the mock controller
//! (issue #116).
//!
//! Reference: closed form. A tool whose table offset is `e` away from the truth cuts `e`
//! beside where it is sent, so what the operator measures is the commanded size from the
//! program plus the error, and the stored offset has to move by `−e`. That the programs
//! really cut that way is tested in IntuiCAM on a running LinuxCNC.
//!
//! With `INTUIGUI_SCREENSHOTS=1` the test also writes the pictures in `docs/images/`.

use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Axis, Command, OperatingMode, ProgramState, ToolEntry, ToolValues};

type H = Harness<'static, IntuiGui>;

/// The table of a lathe with three tools of the Intui standard set.
fn harness(dir: &Path) -> H {
    let mut cfg = MockConfig::modulathe_v2();
    let entry = |number, nose_radius, q, comment: &str| ToolEntry {
        number,
        pocket: Some(number),
        x_offset: 0.0,
        z_offset: 0.0,
        x_wear: 0.0,
        z_wear: 0.0,
        nose_radius,
        orientation: Some(q),
        comment: comment.into(),
    };
    cfg.tools = vec![
        entry(1, 0.4, 2, "SDJCR1212F07 all outside turning"),
        entry(3, 0.2, 2, "MGEHR1212-2 grooving and parting"),
        entry(9, 0.4, 2, "A tool IntuiGUI does not know"),
    ];
    let mut gui = IntuiGui::new(Box::new(MockLathe::new(cfg)));
    gui.machine.set_program_dir(dir.to_path_buf());
    Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui)
}

fn steps(h: &mut H, n: usize) {
    for _ in 0..n {
        h.step();
    }
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).scroll_to_me();
    steps(h, 4);
    h.get_by_label(label).click();
    steps(h, 2);
    // the table is read again a moment later
    sleep(Duration::from_millis(220));
    steps(h, 2);
}

fn enter(h: &mut H, label: &str, typed: &str) {
    h.get_by_label(label).scroll_to_me();
    steps(h, 4);
    h.get_by_label(label).focus();
    h.step();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.step();
    h.get_by_label(label).type_text(typed);
    steps(h, 2);
    h.key_press(egui::Key::Escape);
    steps(h, 2);
}

fn command(h: &mut H, c: Command) {
    let r = h.state_mut().machine.controller_mut().command(&c);
    assert_eq!(r, Ok(()), "{c:?}");
}

fn tool(h: &mut H, number: u32) -> ToolEntry {
    let table = h.state_mut().machine.controller_mut().tool_table();
    table
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .find(|t| t.number == number)
        .unwrap_or_else(|| panic!("no T{number}"))
}

fn shot(h: &mut H, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_none() {
        return;
    }
    h.step();
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
    img.save(dir.join(name)).unwrap_or_else(|e| panic!("{e}"));
}

/// On, homed and away from the bar.
fn ready(h: &mut H) {
    h.step();
    for c in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        command(h, c);
    }
    sleep(Duration::from_millis(400));
    command(h, Command::SetMode(OperatingMode::ManualDataInput));
    command(h, Command::ManualDataInput("G7 G0 X60 Z30".into()));
    sleep(Duration::from_millis(1500));
    h.step();
}

/// Lets the test cuts run to their end.
fn wait(h: &mut H) {
    // the mock moves at the programmed feed; this is not what is tested here
    for _ in 0..600 {
        steps(h, 1);
        let s = h.state_mut().machine.controller_mut().status();
        if s.is_ok_and(|s| s.program_state == ProgramState::Idle) {
            steps(h, 2);
            return;
        }
        sleep(Duration::from_millis(100));
    }
    panic!("the program does not end");
}

/// The X (diameter) and Z words of tool `t`'s feed moves in a round's program.
fn feeds(dir: &Path, round: usize, t: u32) -> (Vec<f64>, Vec<f64>) {
    let text = std::fs::read_to_string(dir.join(format!("set-tools-{round}.ngc")))
        .unwrap_or_else(|e| panic!("{e}"));
    let (mut now, mut x, mut z) = (0, Vec::new(), Vec::new());
    for l in text.lines() {
        if let Some(n) = l.strip_prefix('T') {
            now = n
                .split(' ')
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
        }
        if now == t && l.starts_with("G1 ") {
            for w in l.split(' ').skip(1) {
                let v = w[1..].parse().unwrap_or(f64::NAN);
                if w.starts_with('X') {
                    x.push(v)
                } else {
                    z.push(v)
                }
            }
        }
    }
    (x, z)
}

fn least(v: &[f64]) -> f64 {
    v.iter().copied().fold(f64::INFINITY, f64::min)
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("intuigui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    std::fs::canonicalize(&dir).unwrap_or(dir)
}

#[test]
fn two_tools_are_set_with_typed_readings() {
    let dir = folder("set-tools");
    let mut h = harness(&dir);
    ready(&mut h);
    press(&mut h, "Tools");
    press(&mut h, "Set all");
    // only tools whose shape is known are offered
    h.get_by_label("T1  Turning tool");
    h.get_by_label("T3  Grooving blade");
    assert!(h.query_by_label_contains("T9  ").is_none());
    shot(&mut h, "set-tools-choose.png");
    press(&mut h, "Plan the cuts");
    h.get_by_label("Round 1");
    shot(&mut h, "set-tools-cut.png");
    press(&mut h, "Start the cuts");
    wait(&mut h);

    // T1 stands 0.21 mm too far out: the bar is 0.42 mm thicker than commanded
    let text = std::fs::read_to_string(dir.join("set-tools-1.ngc")).unwrap_or_default();
    let commanded = text
        .lines()
        .filter_map(|l| l.strip_prefix("G0 X")?.parse::<f64>().ok())
        .fold(f64::INFINITY, f64::min);
    enter(&mut h, "T1 turned Ø", &format!("{:.4}", commanded + 0.42));
    press(&mut h, "Calculate the offsets");
    // nothing is stored before the operator has seen it
    assert!(tool(&mut h, 1).x_offset.abs() < 1e-9);
    press(&mut h, "Store this offset");
    assert!(
        (tool(&mut h, 1).x_offset + 0.21).abs() < 1e-3,
        "{:?}",
        tool(&mut h, 1)
    );
    assert!(
        tool(&mut h, 1).z_offset.abs() < 1e-9,
        "T1's Z is the reference"
    );

    // T3 stands 0.3 mm too deep and 0.2 mm too near to the chuck
    h.get_by_label("Round 2");
    press(&mut h, "Start the cuts");
    wait(&mut h);
    let a = least(&feeds(&dir, 2, 1).1);
    let (x, z) = feeds(&dir, 2, 3);
    enter(&mut h, "T3 groove Ø", &format!("{:.4}", least(&x) - 0.6));
    enter(
        &mut h,
        "T3 A to its wall on the chuck side",
        &format!("{:.4}", least(&z) - 0.2 - a),
    );
    shot(&mut h, "set-tools-measure.png");
    press(&mut h, "Calculate the offsets");
    shot(&mut h, "set-tools-store.png");
    press(&mut h, "Store this offset");
    let t = tool(&mut h, 3);
    assert!((t.x_offset - 0.3).abs() < 1e-3, "{t:?}");
    assert!((t.z_offset - 0.2).abs() < 0.01, "{t:?}");
    assert!((t.nose_radius - 0.2).abs() < 1e-9, "the rest stays");
    h.get_by_label("Set: T1, T3");
    assert!(h.state().machine.log().entries().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

// No outside reference: what the page refuses. Regression test.
#[test]
fn it_does_not_cut_on_offsets_changed_since_the_plan_or_beside_the_bar() {
    let dir = folder("set-tools-changed");
    let mut h = harness(&dir);
    ready(&mut h);
    press(&mut h, "Tools");
    press(&mut h, "Set all");
    // the turret stands at the bar
    command(&mut h, Command::ManualDataInput("G7 G0 X10 Z2".into()));
    sleep(Duration::from_millis(1500));
    press(&mut h, "Plan the cuts");
    h.get_by_label_contains("would touch the bar here");
    command(&mut h, Command::ManualDataInput("G7 G0 X60 Z30".into()));
    sleep(Duration::from_millis(1500));
    press(&mut h, "Plan the cuts");
    command(
        &mut h,
        Command::SetTool(ToolValues {
            number: 1,
            x_offset: 1.0,
            z_offset: 0.0,
            x_wear: 0.0,
            z_wear: 0.0,
            nose_radius: 0.4,
            orientation: 2,
        }),
    );
    sleep(Duration::from_millis(220));
    steps(&mut h, 3);
    h.get_by_label("The offsets of T1 were changed. Start again.");
    assert!(h.query_by_label("Start the cuts").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: closed form, the bar came out 0.08 mm too thick, so the tip has to go 0.04 mm
// nearer to the axis. The offset the machine uses changes, the tool's own does not (issue #137).
#[test]
fn a_part_that_is_too_thick_corrects_the_tool() {
    let dir = folder("correction");
    let mut h = harness(&dir);
    ready(&mut h);
    press(&mut h, "Tools");
    enter(&mut h, "Wanted Ø", "20");
    enter(&mut h, "Part's Ø", "20,08");
    press(&mut h, "Correct the tool");
    let t = tool(&mut h, 1);
    assert!((t.x_offset + 0.04).abs() < 1e-9);
    assert!((t.x_wear + 0.04).abs() < 1e-9 && t.own_offset(Axis::X).abs() < 1e-9);
    // the next part is 0.02 mm too thin: the wear takes both corrections
    enter(&mut h, "Wanted Ø", "20");
    enter(&mut h, "Part's Ø", "19.98");
    h.get_by_label("X wear: -0.040 now, will be -0.030");
    press(&mut h, "Correct the tool");
    assert!((tool(&mut h, 1).x_wear + 0.03).abs() < 1e-9);
    // corrections that add up to more than wear are refused
    enter(&mut h, "Wanted Ø", "20");
    enter(&mut h, "Part's Ø", "20.46");
    h.get_by_label_contains("Fit a new insert and touch the tool off.");
    // half a millimetre is not wear
    enter(&mut h, "Wanted Ø", "20");
    enter(&mut h, "Part's Ø", "21");
    h.get_by_label_contains("Check the tool and touch it off again.");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A scan as IntuiSCAN writes it: diameters from the front, with the length of each.
fn scan(steps: &[(f64, f64)]) -> String {
    let dz = 0.05;
    let (mut z, mut samples) = (0.0, Vec::new());
    for (i, (d, length)) in steps.iter().enumerate() {
        let n = (length / dz).round() as usize;
        for k in 0..n {
            // a step flags the samples beside it
            let edge = (i > 0 && k == 0) || (i + 1 < steps.len() && k + 1 == n);
            let r = d / 2.0;
            samples.push(
                serde_json::json!({"z": z - dz / 2.0, "r_mean": r, "r_min": r,
                "r_max": r, "runout": 0.0, "n": 40, "u95_um": 2.0, "flags": u32::from(edge)}),
            );
            z -= dz;
        }
    }
    serde_json::json!({"format": "intuiscan-profile-v1", "units": "mm",
        "axes": "ISO 841: z along spindle, r = radius", "calibration": "test",
        "source": "computed", "dz": dz, "samples": samples})
    .to_string()
}

#[test]
fn a_scan_gives_the_diameters() {
    let dir = folder("set-tools-scan");
    let mut h = harness(&dir);
    ready(&mut h);
    press(&mut h, "Tools");

    // a finished part: its 20 mm seat came out at 20.036
    let part = dir.join("part.json");
    std::fs::write(&part, scan(&[(12.0, 10.0), (20.036, 15.0), (30.0, 10.0)]))
        .unwrap_or_else(|e| panic!("{e}"));
    enter(&mut h, "Wanted Ø", "20");
    press(&mut h, "part.json: Ø 20.036");
    shot(&mut h, "tools-correct.png");
    press(&mut h, "Correct the tool");
    assert!((tool(&mut h, 1).x_offset + 0.018).abs() < 1e-6);

    // the first test cut, scanned: 0.1 mm thicker than it was sent to
    press(&mut h, "Set all");
    press(&mut h, "Plan the cuts");
    press(&mut h, "Start the cuts");
    wait(&mut h);
    let text = std::fs::read_to_string(dir.join("set-tools-1.ngc")).unwrap_or_default();
    let commanded = text
        .lines()
        .filter_map(|l| l.strip_prefix("G0 X")?.parse::<f64>().ok())
        .fold(f64::INFINITY, f64::min);
    let shoulder = -least(&feeds(&dir, 1, 1).1);
    std::fs::remove_file(&part).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(
        dir.join("bar.json"),
        scan(&[(commanded + 0.1, shoulder), (22.0, 8.0)]),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    steps(&mut h, 2);
    press(&mut h, "Use bar.json");
    press(&mut h, "Store this offset");
    assert!((tool(&mut h, 1).x_offset + 0.018 + 0.05).abs() < 1e-3);
    // the next rounds are scanned too
    press(&mut h, "Start the cuts");
    wait(&mut h);
    assert!(h.query_by_label("Calculate the offsets").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
