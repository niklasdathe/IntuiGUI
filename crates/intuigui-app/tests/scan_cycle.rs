//! The scan cycle and its report on the program page (issue #75, roadmap backlog 8, steps
//! 8.1 and 8.5): the path is shown, the operator starts it, the profile arrives, and each
//! size gets its decision.
//!
//! References:
//! - the true diameters behind IntuiSCAN's simulated scan (`tests/programs/scans/SOURCE.md`);
//! - IntuiCAM's own command line at the pinned commit (`intuicam measurement-report`,
//!   `tests/programs/reports/SOURCE.md`);
//! - closed forms for the path: the beam runs a fixed distance in front of the tools.
//!
//! No scanner has been built: every profile here is simulated. The controller is the mock
//! with a clock the test turns. With `INTUIGUI_SCREENSHOTS=1` it also writes
//! `docs/images/cycle-*.png`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuicam_geom::lathe::Zr;
use intuicam_project::Decision;
use intuigui_app::report::Report;
use intuigui_app::scan_cycle::{INTUI_AHEAD, ScanPath, Scanner, Source, simulate};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_controller::Controller;
use intuigui_protocol::{
    Axis, Capabilities, Command, CommandError, Event, IoValue, MachineStatus, OperatingMode,
    ProgramState, ToolEntry,
};

/// The answer to the bar and the zero, asked before a program runs (issue #221).
const HELD: &str = "It is held like this and the zero is set";

type H = Harness<'static, IntuiGui>;

/// The mock lathe, shared with the test so that it can turn the clock.
#[derive(Clone)]
struct Lathe(Arc<Mutex<MockLathe>>, Capabilities);

impl Lathe {
    fn new(c: MockConfig) -> Lathe {
        let m = MockLathe::with_manual_clock(c);
        let caps = m.capabilities().clone();
        Lathe(Arc::new(Mutex::new(m)), caps)
    }

    fn get(&self) -> MutexGuard<'_, MockLathe> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send(&self, c: Command) {
        let sent = self.get().command(&c);
        sent.unwrap_or_else(|e| panic!("{c:?}: {e}"));
    }

    fn wait(&self, s: f64) {
        self.get().advance(Duration::from_secs_f64(s));
    }
}

impl Controller for Lathe {
    fn capabilities(&self) -> &Capabilities {
        &self.1
    }
    fn status(&mut self) -> Result<MachineStatus, CommandError> {
        self.get().status()
    }
    fn command(&mut self, c: &Command) -> Result<(), CommandError> {
        self.get().command(c)
    }
    fn events(&mut self) -> Result<Vec<Event>, CommandError> {
        self.get().events()
    }
    fn read_io(&mut self, n: &[&str]) -> Result<Vec<IoValue>, CommandError> {
        self.get().read_io(n)
    }
    fn write_io(&mut self, n: &str, v: &IoValue) -> Result<(), CommandError> {
        self.get().write_io(n, v)
    }
    fn tool_table(&mut self) -> Result<Vec<ToolEntry>, CommandError> {
        self.get().tool_table()
    }
}

fn programs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs")
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// A folder of its own with copies of `files`.
fn folder(files: &[&str]) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("intuigui-cycle-{}-{n}", std::process::id()));
    std::fs::remove_dir_all(&dir).unwrap_or(());
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    for f in files {
        let from = programs().join(f);
        let name = from.file_name().unwrap_or_else(|| panic!("{f}"));
        std::fs::copy(&from, dir.join(name)).unwrap_or_else(|e| panic!("{f}: {e}"));
    }
    dir
}

/// The program page on a lathe that is on and homed, with a scanner. The part's front face
/// is at machine Z `zero`.
fn page(c: MockConfig, dir: &Path, scanner: Scanner, zero: f64) -> (H, Lathe) {
    let lathe = Lathe::new(c);
    lathe.send(Command::ResetEmergencyStop);
    lathe.send(Command::PowerOn);
    lathe.send(Command::HomeAll);
    lathe.wait(2.0);
    lathe.send(Command::SetMode(OperatingMode::ManualDataInput));
    // the second offset first, so that the first one is active at the end
    for offset in [2, 1] {
        lathe.send(Command::SelectWorkOffset(offset));
        lathe.wait(0.1);
        lathe.send(Command::TouchOffWork {
            axis: Axis::Z,
            position: -zero,
        });
        lathe.wait(0.1);
    }
    let mut gui = IntuiGui::new(Box::new(lathe.clone()));
    gui.machine.set_expert(true);
    gui.machine.set_program_dir(dir.to_path_buf());
    gui.machine.set_scanner(scanner);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    press(&mut h, "Program");
    (h, lathe)
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    for _ in 0..3 {
        h.step();
    }
}

fn enter(h: &mut H, label: &str, value: &str) {
    h.get_by_label(label).focus();
    h.step();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.step();
    h.get_by_label(label).type_text(value);
    h.step();
    // the pad closes over the buttons
    h.key_press(egui::Key::Enter);
    h.step();
    h.step();
}

fn choose(h: &mut H, menu: &str, entry: &str) {
    press(h, menu);
    h.get_by_label_contains(entry).scroll_to_me();
    for _ in 0..4 {
        h.step();
    }
    h.get_by_label_contains(entry).click();
    for _ in 0..3 {
        h.step();
    }
}

/// Steps until IntuiCAM has finished and `label` is there.
fn wait_for(h: &mut H, label: &str) {
    let t0 = Instant::now();
    while h.query_by_label_contains(label).is_none() {
        assert!(t0.elapsed() < Duration::from_secs(120), "no \"{label}\"");
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    h.step();
    h.step();
}

fn enabled(h: &H, label: &str) -> bool {
    !h.get_by_label(label).accesskit_node().is_disabled()
}

/// Turns the clock until the program has ended. Returns the machine positions on the way.
fn run_out(h: &mut H, lathe: &Lathe, dt: f64) -> Vec<MachineStatus> {
    let mut seen = Vec::new();
    for _ in 0..40_000 {
        let s = lathe.get().status().unwrap_or_else(|e| panic!("{e}"));
        let state = s.program_state;
        seen.push(s);
        match state {
            ProgramState::Idle => break,
            ProgramState::Paused => lathe.send(Command::Resume),
            ProgramState::Running => {}
        }
        lathe.wait(dt);
        h.state_mut().machine.poll();
    }
    for _ in 0..4 {
        h.step();
    }
    seen
}

fn at(s: &MachineStatus, a: Axis) -> f64 {
    let v = s.machine_position.iter().find(|(x, _)| *x == a);
    v.map_or(f64::NAN, |(_, v)| *v)
}

fn picture(h: &mut H, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_none() {
        return;
    }
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    let to = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
    img.save(to.join(format!("cycle-{name}.png")))
        .unwrap_or_else(|e| panic!("save: {e}"));
}

fn report(h: &H) -> &Report {
    let cycle = h.state().machine.program_page().cycle();
    cycle
        .and_then(|c| c.report())
        .unwrap_or_else(|| panic!("no result"))
}

/// Plans the two-sided sample part and runs its second side.
fn second_side(h: &mut H, lathe: &Lathe) {
    press(h, "showcase_shaft.step");
    wait_for(h, "Plan the part");
    choose(h, "Material", "42CrMo4");
    choose(h, "Threads", "M24x1.5-6g");
    enter(h, "Bar Ø", "36");
    enter(h, "Finish Ra", "0.8");
    press(h, "Plan the part");
    wait_for(h, "It is held like this");
    press(h, "Side 2");
    press(h, "It is held like this and the zero is set");
    press(h, "Run program");
    run_out(h, lathe, 0.2);
}

fn path() -> ScanPath {
    ScanPath {
        back: -49.0,
        front: 2.0,
        stops: vec![-40.0, -10.0],
        dwell: 2.0,
        rpm: 571.8,
        max_gap: 0.06,
        ahead: 109.0,
        tools_x: 60.0,
        offset: "G54",
    }
}

// Reference: closed form. 51 mm at IntuiSCAN's 1 mm/s take 51 s, two stops 2 s each; the
// slide stands 109 mm behind the beam, so the way is Z60 to Z111. `G53` and the diameter
// words of `G7`: LinuxCNC's G-code reference.
#[test]
fn the_path_is_a_program_that_moves_the_beam_along_the_part() {
    let p = path();
    assert!((p.seconds_from(-49.0) - 55.0).abs() < 1e-9);
    assert!((p.seconds_from(-20.0) - 24.0).abs() < 1e-9);
    let text = p.program();
    let lines: Vec<&str> = text.lines().collect();
    let place = |l: &str| {
        lines
            .iter()
            .position(|x| *x == l)
            .unwrap_or_else(|| panic!("no {l} in {text}"))
    };
    // the tools are out before the slide moves, and the spindle turns before the scan
    assert!(place("G00 G53 X120") < place("G54 G00 Z60"));
    assert!(place("G54 G00 Z60") < place("G97 S571.8 M03"));
    assert!(place("G97 S571.8 M03") < place("G01 Z69 F60"));
    assert!(place("G01 Z69 F60") < place("G01 Z99 F60"));
    assert!(place("G01 Z99 F60") < place("G01 Z111 F60"));
}

// Reference: closed form: a cylinder of Ø20 in front of one of Ø30 with the step at z -20. A
// sample 0.2 mm long that has the step in it shows two radii and is flagged, every other one
// has the radius of its cylinder to 0.3 µm.
#[test]
fn a_simulated_scan_shows_the_part_and_says_that_it_is_simulated() {
    let part = [
        (0.0, 0.0),
        (0.0, 10.0),
        (-20.0, 10.0),
        (-20.0, 15.0),
        (-50.0, 15.0),
    ];
    let part = part.map(|(z, r)| Zr::new(z, r));
    let p = simulate(&part, &path());
    assert_eq!(p.source.as_deref(), Some("sim"));
    let mut flagged = 0;
    for s in &p.samples {
        let (z, r) = (s.z.unwrap_or(f64::NAN), s.r_mean.unwrap_or(f64::NAN));
        if s.flags != 0 {
            flagged += 1;
            assert!((z + 20.0).abs() < 0.11, "flagged at {z}");
        } else {
            let want = if z > -20.0 { 10.0 } else { 15.0 };
            assert!((r - want).abs() <= 0.0003 + 1e-9, "{r} at {z}");
        }
    }
    assert!((1..=2).contains(&flagged), "{flagged}");
    assert!(p.samples.len() > 200);
}

// Reference: IntuiCAM's `measurement-report --data` for the same part and scan
// (`tests/programs/reports/SOURCE.md`). The page has to say the same of every size. The
// profile stands in the frame of the second set-up here, so the page turns it back.
#[test]
fn the_report_is_the_one_intuicam_writes() {
    let dir = folder(&["steps/showcase_shaft.step"]);
    let scans = folder(&[]);
    // an old scan in the folder is not taken for the new one
    let old = programs().join("scans/collar_shaft.json");
    std::fs::copy(old, scans.join("old.json")).unwrap_or_else(|e| panic!("{e}"));
    let scanner = Scanner {
        ahead: INTUI_AHEAD,
        source: Source::Folder(scans.clone()),
    };
    let (mut h, lathe) = page(MockConfig::modulathe_v2(), &dir, scanner, 60.0);
    second_side(&mut h, &lathe);
    press(&mut h, "Scan the finished part");
    assert!(!enabled(&h, "Start the scan"), "no serial number yet");
    enter(&mut h, "Serial number", "0007");
    press(&mut h, "Start the scan");
    run_out(&mut h, &lathe, 0.2);
    h.get_by_label("The scanner works out the profile.");
    std::thread::sleep(Duration::from_millis(600));
    h.step();
    assert!(
        h.state()
            .machine
            .program_page()
            .cycle()
            .is_some_and(|c| c.report().is_none())
    );

    let profile = programs().join("reports/showcase_side_2.json");
    std::fs::copy(profile, scans.join("new.json")).unwrap_or_else(|e| panic!("{e}"));
    wait_for(&mut h, "Open the report");
    let want: serde_json::Value =
        serde_json::from_str(&read(&programs().join("reports/showcase.expected.json")))
            .unwrap_or_else(|e| panic!("{e}"));
    let items = want["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items"));
    let r = report(&h);
    assert_eq!(r.rows.len() + r.not_seen, items.len());
    let mut measured = 0;
    for row in &r.rows {
        let of = |i: &&serde_json::Value| {
            i["label"] == row.label.as_str()
                && i["value"].is_null() == row.measured.is_none()
                && row.measured.is_none_or(|(v, _)| {
                    i["value"]["mean"]
                        .as_f64()
                        .is_some_and(|w| (v - w).abs() < 1e-6)
                })
        };
        let i = items.iter().find(of);
        let i = i.unwrap_or_else(|| panic!("IntuiCAM has no {row:?}"));
        let decision = serde_json::to_value(row.decision).unwrap_or_default();
        assert_eq!(i["decision"], decision, "{}", row.label);
        measured += usize::from(row.measured.is_some());
    }
    assert!(measured >= 3, "{measured} sizes measured");
    // both files are kept, under the part's name and its number
    let pdf = dir.join("scans/showcase_shaft-0007.pdf");
    let pdf = std::fs::read(&pdf).unwrap_or_else(|e| panic!("{}: {e}", pdf.display()));
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(dir.join("scans/showcase_shaft-0007.json").exists());
}

// Reference: as in `lid.rs`, nothing turns or moves while the lid is open (ISO 14119,
// clause **unverified**), so a scan cannot start either.
#[test]
fn a_scan_waits_for_the_lid_to_be_shut() {
    let dir = folder(&["steps/showcase_shaft.step"]);
    let config = MockConfig {
        lid: true,
        ..MockConfig::modulathe_v2()
    };
    let (mut h, lathe) = page(config, &dir, Scanner::simulated(), 60.0);
    second_side(&mut h, &lathe);
    press(&mut h, "Scan the finished part");
    lathe.wait(0.5);
    h.step();
    enter(&mut h, "Serial number", "0007");
    assert!(enabled(&h, "Start the scan"));
    lathe.send(Command::UnlockLid);
    lathe.wait(0.5);
    h.step();
    assert!(!enabled(&h, "Start the scan"));
    h.get_by_label("Shut the lid first.");
    lathe.get().shut_lid();
    h.step();
    assert!(enabled(&h, "Start the scan"));
}

// Reference: the closed form of the way, and ISO 286-2 for the fit. The simulated part is as
// planned, so no size may be outside its limits.
#[test]
fn a_finished_part_is_scanned_and_reported() {
    let dir = folder(&["steps/showcase_shaft.step"]);
    let (mut h, lathe) = page(MockConfig::modulathe_v2(), &dir, Scanner::simulated(), 60.0);
    second_side(&mut h, &lathe);
    picture(&mut h, "offer");
    press(&mut h, "Scan the finished part");
    // LinuxCNC goes back to G54 at the end of a program (M02): the page picks G55 again
    lathe.wait(0.5);
    h.step();
    enter(&mut h, "Serial number", "0007");
    picture(&mut h, "path");
    assert!(!enabled(&h, "Run program"));
    let before = lathe.get().status().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        before.program_state,
        ProgramState::Idle,
        "nothing moved yet"
    );
    press(&mut h, "Start the scan");
    for _ in 0..100 {
        lathe.wait(0.2);
        h.step();
    }
    picture(&mut h, "running");
    let seen = run_out(&mut h, &lathe, 0.2);
    // the tools stay out all the time
    assert!(seen.iter().all(|s| (at(s, Axis::X) - 66.0).abs() < 1e-6));
    let last = seen.last().map_or(f64::NAN, |s| at(s, Axis::Z));
    assert!(
        (last - (60.0 + INTUI_AHEAD + 2.0)).abs() < 1e-6,
        "ends at {last}"
    );
    wait_for(&mut h, "Open the report");
    picture(&mut h, "report");
    let r = report(&h);
    assert!(r.simulated);
    assert!(r.rows.iter().all(|r| r.decision != Decision::NonConform));
    // k5 of 18 to 30 mm is +11 / +2 µm (ISO 286-2), machined to its middle
    let k5 = r.rows.iter().find(|r| r.label == "Ø20 k5");
    let k5 = k5.and_then(|r| r.measured).map_or(f64::NAN, |m| m.0);
    assert!((k5 - 20.0065).abs() < 0.0003, "{k5}");
    // the same number again does not overwrite the first scan
    press(&mut h, "Scan again");
    press(&mut h, "Start the scan");
    lathe.wait(0.2);
    h.step();
    run_out(&mut h, &lathe, 0.2);
    wait_for(&mut h, "Open the report");
    assert!(dir.join("scans/showcase_shaft-0007-2.pdf").exists());
    press(&mut h, "Done");
    assert!(h.state().machine.program_page().cycle().is_none());
}

// Reference: IntuiCAM's finding for this part: the blade leaves a web of Ø2 or so, so
// nothing holds it true after the program (bending of a round bar, `Made::of`).
#[test]
fn a_part_that_was_cut_off_is_not_scanned() {
    let dir = folder(&["steps/collar_shaft.step"]);
    let (mut h, lathe) = page(MockConfig::modulathe_v2(), &dir, Scanner::simulated(), 60.0);
    press(&mut h, "collar_shaft.step");
    wait_for(&mut h, "Plan the part");
    choose(&mut h, "Material", "Carbon steel C45");
    press(&mut h, "Measure, then part off");
    press(&mut h, "Plan the part");
    wait_for(&mut h, "It is held like this");
    press(&mut h, "It is held like this and the zero is set");
    assert!(h.query_by_label_contains("No scan").is_none());
    press(&mut h, "Run program");
    run_out(&mut h, &lathe, 0.2);
    h.get_by_label_contains("No scan: the program cuts the part off");
    assert!(h.query_by_label("Scan the finished part").is_none());
    assert!(h.query_by_label("Part it off").is_none());
    picture(&mut h, "cut-off");
}

fn labels(h: &H) -> Vec<String> {
    let all = h.query_all_by_label_contains("");
    all.filter_map(|n| n.accesskit_node().label()).collect()
}

/// The text of the program that would run.
fn picked(h: &H) -> String {
    let p = h.state().machine.program_page().selected_program();
    read(p.unwrap_or_else(|| panic!("no program")))
}

// Reference: the two programs IntuiCAM's command line writes for this part with
// `--part-off-separately` (`programs/steps/SOURCE.md`); run one after the other on LinuxCNC
// they cut the same part as the single one (IntuiCAM, `closed_loop_part.rs`). The simulated
// part is as planned, so no size may be outside its limits.
#[test]
fn a_part_is_scanned_on_its_bar_and_then_parted_off() {
    let expected = |name: &str| read(&programs().join(format!("steps/{name}.ngc.expected")));
    let dir = folder(&["steps/collar_shaft.step"]);
    let (mut h, lathe) = page(MockConfig::modulathe_v2(), &dir, Scanner::simulated(), 60.0);
    press(&mut h, "collar_shaft.step");
    wait_for(&mut h, "Plan the part");
    choose(&mut h, "Material", "Carbon steel C45");
    // on a lathe with a scanner nobody has to ask for it
    picture(&mut h, "stop-before-parting");
    press(&mut h, "Plan the part");
    wait_for(&mut h, "It is held like this");
    assert_eq!(picked(&h), expected("collar_shaft_turned"));
    // the program that parts off can be looked at, but does not run before the part is turned
    press(&mut h, "Parting off");
    assert_eq!(picked(&h), expected("collar_shaft_part_off"));
    h.get_by_label("Turn the part first.");
    assert!(!enabled(&h, "Run program"));
    press(&mut h, "Parting off");
    press(&mut h, "It is held like this and the zero is set");
    assert!(h.query_by_label("Part it off").is_none());
    press(&mut h, "Run program");
    run_out(&mut h, &lathe, 0.2);
    h.get_by_label("Measure the part, then part it off.");
    h.get_by_label_contains("The part is turned. Leave it in the chuck");
    assert!(h.query_by_label_contains("let it stand out").is_none());
    picture(&mut h, "turned");

    press(&mut h, "Scan the finished part");
    enter(&mut h, "Serial number", "1");
    picture(&mut h, "on-bar-path");
    press(&mut h, "Start the scan");
    lathe.wait(0.2);
    h.step();
    assert!(
        h.query_by_label("Part it off").is_none(),
        "while it scans: {:?}",
        labels(&h)
    );
    run_out(&mut h, &lathe, 0.2);
    wait_for(&mut h, "Part it off");
    let r = report(&h);
    assert!(!r.rows.is_empty());
    assert!(r.rows.iter().all(|r| r.decision != Decision::NonConform));
    picture(&mut h, "scanned-on-bar");

    // the part is where it was, so it is not asked for again
    press(&mut h, "Part it off");
    assert_eq!(picked(&h), expected("collar_shaft_part_off"));
    assert!(enabled(&h, "Run program"));
    picture(&mut h, "part-off");
    press(&mut h, "Run program");
    run_out(&mut h, &lathe, 0.2);
    // and the page is ready for the next one
    h.get_by_label_contains("Take the part off the machine.");
    h.get_by_label("Put the bar in the chuck.");
    assert_eq!(picked(&h), expected("collar_shaft_turned"));
    assert!(!enabled(&h, "Run program"));
}

/// The scan of `collar_shaft` with every surface but the groove `thicker` on the diameter, as if
/// a scanner had measured it.
fn thicker_scan(to: &Path, thicker: f64) {
    let text = read(&programs().join("scans/collar_shaft.json"));
    let mut json: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}"));
    json["source"] = "scanner".into();
    for s in json["samples"].as_array_mut().into_iter().flatten() {
        if s["r_mean"].as_f64().is_none_or(|r| r < 9.0) {
            continue;
        }
        for k in ["r_mean", "r_min", "r_max"] {
            if let Some(r) = s[k].as_f64() {
                s[k] = (r + thicker / 2.0).into();
            }
        }
    }
    std::fs::write(to, json.to_string()).unwrap_or_else(|e| panic!("{e}"));
}

// Reference: closed form. A tool moved by `c` cuts `2c` off the diameter, so with Ø20, Ø20 and
// Ø30 (±0.2) measured as they are the wear that brings them to the middle on average is half the
// mean difference; the groove was cut by another tool and stays out of it. ISO 14253-1 decides.
#[test]
fn a_part_that_is_too_thick_is_turned_again_with_a_corrected_tool() {
    let dir = folder(&["steps/collar_shaft.step"]);
    let scans = folder(&[]);
    let scanner = Scanner {
        ahead: INTUI_AHEAD,
        source: Source::Folder(scans.clone()),
    };
    let (mut h, lathe) = page(MockConfig::modulathe_v2(), &dir, scanner, 60.0);
    press(&mut h, "collar_shaft.step");
    wait_for(&mut h, "Plan the part");
    choose(&mut h, "Material", "Carbon steel C45");
    press(&mut h, "Plan the part");
    wait_for(&mut h, "It is held like this");
    press(&mut h, "It is held like this and the zero is set");
    let turning = picked(&h);
    let table = |h: &mut H| {
        let c = h.state_mut().machine.controller_mut();
        c.tool_table().unwrap_or_else(|e| panic!("{e}"))
    };
    let before = table(&mut h);
    let scan = |h: &mut H, name: &str, thicker: f64| {
        press(h, "Run program");
        run_out(h, &lathe, 0.2);
        press(h, "Scan the finished part");
        enter(h, "Serial number", name);
        press(h, "Start the scan");
        run_out(h, &lathe, 0.2);
        thicker_scan(&scans.join(format!("{name}.json")), thicker);
        wait_for(h, "Open the report");
    };
    scan(&mut h, "1", 0.3);
    let rows = report(&h).rows.clone();
    let outside: Vec<_> = rows
        .iter()
        .filter(|r| r.decision == Decision::NonConform)
        .collect();
    assert_eq!(outside.len(), 3, "{rows:?}");
    let off = |r: &&intuigui_app::report::Row| r.measured.map_or(0.0, |(v, _)| r.asked - v);
    let want = outside.iter().map(off).sum::<f64>() / 3.0;
    picture(&mut h, "too-thick");

    press(&mut h, "Correct the wear and turn it again");
    lathe.wait(0.2);
    h.step();
    let after = table(&mut h);
    let changed: Vec<_> = before.iter().zip(&after).filter(|(a, b)| a != b).collect();
    let [(a, b)] = changed[..] else {
        panic!("{changed:?}");
    };
    assert!(
        (b.x_wear - a.x_wear - want / 2.0).abs() < 6e-4,
        "{want} {b:?}"
    );
    assert!((b.x_offset - a.x_offset - want / 2.0).abs() < 6e-4);
    assert_eq!((b.z_offset, b.z_wear), (a.z_offset, a.z_wear));

    // the same program is ready, and nobody has to say again how the part is held
    assert_eq!(picked(&h), turning);
    assert!(enabled(&h, "Run program"), "{:?}", labels(&h));
    scan(&mut h, "2", 0.3 + want);
    let r = report(&h);
    assert!(
        r.rows.iter().all(|r| r.decision != Decision::NonConform),
        "{:?}",
        r.rows
    );
    assert!(h.query_by_label_contains("Correct the wear").is_none());
    h.get_by_label("Part it off");
}

// Reference: IntuiCAM's `docs/job-handoff.md`, "Turn, scan, part off": the job file names the
// two programs in the order they run, and the screen sees to the order.
#[test]
fn two_programs_from_a_folder_are_run_in_their_order() {
    let dir = folder(&[]);
    for (from, to) in [
        ("collar_shaft_turned.ngc", "collar_shaft.ngc"),
        ("collar_shaft_part_off.ngc", "collar_shaft_part_off.ngc"),
        ("collar_shaft_turned.intuijob", "collar_shaft.intuijob"),
    ] {
        let from = programs().join(format!("steps/{from}.expected"));
        std::fs::copy(from, dir.join(to)).unwrap_or_else(|e| panic!("{to}: {e}"));
    }
    let (mut h, lathe) = page(MockConfig::modulathe_v2(), &dir, Scanner::simulated(), 60.0);
    press(&mut h, "collar_shaft_part_off.ngc");
    h.get_by_label_contains("Run collar_shaft.ngc first.");
    // on a raw bar it would cut off an unturned piece, so it is asked once
    assert!(!enabled(&h, "Run program") && !enabled(&h, "One line"));
    press(&mut h, "It is turned and still in the chuck");
    assert!(enabled(&h, "Run program"));
    press(&mut h, "collar_shaft.ngc");
    assert!(h.query_by_label_contains("Run collar_shaft").is_none());
    assert!(h.query_by_label("Part it off").is_none());
    press(&mut h, HELD);
    press(&mut h, "Run program");
    run_out(&mut h, &lathe, 0.2);
    press(&mut h, "Part it off");
    assert_eq!(picked(&h), read(&dir.join("collar_shaft_part_off.ngc")));
    assert!(enabled(&h, "Run program"));
    press(&mut h, "Run program");
    run_out(&mut h, &lathe, 0.2);
    // the part is off: the next one has to be turned first
    assert!(h.query_by_label("Run program").is_none());
    press(&mut h, "A new bar is in");
    assert_eq!(picked(&h), read(&dir.join("collar_shaft.ngc")));
    assert!(!enabled(&h, "Run program"));
    press(&mut h, HELD);
    assert!(enabled(&h, "Run program"));
}

// Reference: none outside; a regression test. The turned part can be taken out and another
// one turned: the page then asks for the bar as before the first one.
#[test]
fn a_new_bar_can_be_put_in_instead_of_parting_off() {
    let dir = folder(&["steps/collar_shaft.step"]);
    let (mut h, lathe) = page(MockConfig::modulathe_v2(), &dir, Scanner::simulated(), 60.0);
    press(&mut h, "collar_shaft.step");
    wait_for(&mut h, "Plan the part");
    choose(&mut h, "Material", "Carbon steel C45");
    press(&mut h, "Plan the part");
    wait_for(&mut h, "It is held like this");
    press(&mut h, "It is held like this and the zero is set");
    press(&mut h, "Run program");
    run_out(&mut h, &lathe, 0.2);
    press(&mut h, "Put a new bar in");
    h.get_by_label_contains("let it stand out");
    assert!(h.query_by_label("Part it off").is_none());
    assert!(!enabled(&h, "Run program"));
    press(&mut h, "It is held like this and the zero is set");
    assert!(enabled(&h, "Run program"));
}

// Reference: the programs IntuiCAM itself writes for the project
// (`intuicam_project::Job::machine_files`).
#[test]
fn a_project_that_asks_for_it_is_scanned_on_its_bar() {
    let text = read(&programs().join("parts/collar_shaft.intuicam"));
    let mut project = intuicam_project::Project::from_json(&text).unwrap_or_else(|e| panic!("{e}"));
    project.settings.part_off_separately = true;
    let dir = folder(&[]);
    std::fs::write(dir.join("collar_shaft.intuicam"), project.to_json())
        .unwrap_or_else(|e| panic!("{e}"));
    let mut job = intuicam_project::Job::from_project(project);
    let files = job
        .machine_files("collar_shaft")
        .unwrap_or_else(|e| panic!("{e}"));
    let (mut h, lathe) = page(MockConfig::modulathe_v2(), &dir, Scanner::simulated(), 60.0);
    press(&mut h, "collar_shaft.intuicam");
    assert_eq!(picked(&h), files[0].1);
    press(&mut h, HELD);
    press(&mut h, "Run program");
    run_out(&mut h, &lathe, 0.2);
    h.get_by_label("Scan the finished part");
    press(&mut h, "Part it off");
    assert_eq!(picked(&h), files[1].1);
    press(&mut h, "Run program");
    let run = lathe.get().status().unwrap_or_else(|e| panic!("{e}"));
    let run = run.program.unwrap_or_default();
    assert!(run.ends_with("collar_shaft_part_off.ngc"), "{run}");
}

/// Scans the unknown part on the page.
fn scan_unknown(h: &mut H, lathe: &Lathe) {
    press(h, "Scan a part");
    enter(h, "Front face to jaws", "50");
    enter(h, "Name of the part", "old shaft");
    press(h, "Start the scan");
    lathe.wait(0.2);
    h.step();
    run_out(h, lathe, 0.2);
}

// Reference: the true diameters the simulated scan started from (Ø19.993 is the one behind
// the groove), and ISO 14253-1 for the decision: a size typed without a fit has the general
// tolerance of ISO 2768-1 m, ±0.2 mm from 6 to 30 mm.
#[test]
fn a_part_is_scanned_changed_and_scanned_again() {
    let dir = folder(&[]);
    let (mut h, lathe) = page(MockConfig::modulathe_v2(), &dir, Scanner::simulated(), 20.0);
    scan_unknown(&mut h, &lathe);
    // it opens as a part to change, and how far it stands out is not asked again
    assert!(dir.join("old_shaft.json").exists());
    h.get_by_label_contains("Diameter Ø20.0");
    enter(&mut h, "In the jaws", "25");
    press(&mut h, "Solid");
    choose(&mut h, "Material", "Carbon steel C45");
    press(&mut h, "Held like this");
    for (surface, size) in [("Diameter Ø20.0", "19.6"), ("Diameter Ø19.99", "19 h6")] {
        h.get_by_label_contains(surface).click();
        h.step();
        h.step();
        enter(&mut h, "New diameter", size);
        press(&mut h, "Change it");
    }
    press(&mut h, "Run program");
    run_out(&mut h, &lathe, 0.2);
    press(&mut h, "Scan it again");
    enter(&mut h, "Serial number", "1");
    press(&mut h, "Start the scan");
    lathe.wait(0.2);
    h.step();
    run_out(&mut h, &lathe, 0.2);
    wait_for(&mut h, "Change it further");
    picture(&mut h, "compared");
    let r = report(&h);
    assert_eq!(r.rows.len(), 2, "{:?}", r.rows);
    assert_eq!(r.rows[0].label, "Ø19.6 ±0.2");
    assert_eq!(r.rows[1].label, "Ø19 h6");
    // h6 of 18 to 30 mm: 0 / -13 µm (ISO 286-2)
    let limits = r.rows[1].limits.map(|l| l.unwrap_or(f64::NAN));
    assert!((limits[0] - 18.987).abs() < 1e-9 && (limits[1] - 19.0).abs() < 1e-9);
    assert!(r.rows.iter().all(|r| r.decision == Decision::Conform));
    press(&mut h, "Change it further");
    assert!(dir.join("old_shaft-1.json").exists());
    let page = h.state().machine.program_page();
    let part = page.scan().unwrap_or_else(|| panic!("no scan")).part();
    let measured = part.features.iter().filter_map(|f| f.measured);
    assert!(
        measured
            .into_iter()
            .any(|m| (m.diameter_mm - 19.6).abs() < 0.002)
    );
}

// Reference: LinuxCNC reports line 0 after a stop (`docs/bridge/linuxcnc-observed.md`), and
// the mock does the same.
#[test]
fn a_scan_that_is_stopped_gives_no_result() {
    let dir = folder(&[]);
    let (mut h, lathe) = page(MockConfig::modulathe_v2(), &dir, Scanner::simulated(), 20.0);
    press(&mut h, "Scan a part");
    enter(&mut h, "Front face to jaws", "50");
    enter(&mut h, "Name of the part", "x");
    // the path the LinuxCNC test runs (`program_run_live.rs`)
    let status = lathe.get().status().unwrap_or_else(|e| panic!("{e}"));
    let shown = h.state().machine.program_page().cycle();
    let want = ScanPath {
        stops: Vec::new(),
        dwell: 0.0,
        max_gap: 0.0,
        tools_x: 66.0,
        ..path()
    };
    assert_eq!(shown.map(|c| c.path(&status)), Some(Ok(want)));
    press(&mut h, "Start the scan");
    lathe.wait(10.0);
    h.step();
    h.get_by_label("The scanner runs along the part.");
    press(&mut h, "Stop program");
    h.step();
    h.get_by_label("The scan was stopped before its end.");
    assert!(enabled(&h, "Start the scan"));
    assert!(!dir.join("x.json").exists());
}

/// The Intui lathe with its own tools in the turret, as IntuiCAM's library has them, and
/// `more`.
fn intui(more: &[(u32, u32, f64, &str)]) -> MockConfig {
    let library = intuicam_tooling::ToolLibrary::builtin_by_id("intui-standard");
    let library = library.unwrap_or_else(|| panic!("no library"));
    let entry = |number, pocket, z_offset, name: &str| ToolEntry {
        number,
        pocket,
        x_offset: 0.0,
        z_offset,
        x_wear: 0.0,
        z_wear: 0.0,
        nose_radius: 0.0,
        orientation: None,
        comment: name.into(),
    };
    let own = library.tools.iter();
    let own = own.map(|t| entry(t.number, library.station_of(t.number), 0.0, &t.name));
    let more = more
        .iter()
        .map(|(n, p, z, name)| entry(*n, Some(*p), *z, name));
    MockConfig {
        tools: own.chain(more).collect(),
        ..MockConfig::intui_lathe()
    }
}

/// Opens the scan of a part that stands `out` mm out of the jaws, whose front is at machine
/// Z `zero`.
fn long_part(c: MockConfig, dir: &Path, zero: f64, out: &str) -> (H, Lathe) {
    let (mut h, lathe) = page(c, dir, Scanner::simulated(), zero);
    press(&mut h, "Scan a part");
    enter(&mut h, "Front face to jaws", out);
    enter(&mut h, "Name of the part", "long shaft");
    (h, lathe)
}

fn shown_path(h: &H, lathe: &Lathe) -> Result<ScanPath, String> {
    let status = lathe.get().status().unwrap_or_else(|e| panic!("{e}"));
    let page = h.state().machine.program_page();
    page.cycle()
        .unwrap_or_else(|| panic!("no scan"))
        .path(&status)
}

// Reference: IntuiLATHE. `mechanics/design/motion.json`: the slide ends at machine Z 160.5
// (the simulator's `configs/intui_lathe/machine.inc` too); `mechanics/design/concept.py`: the
// beam runs 109 mm in front of the tools or, with the scanner in front, 59.5 mm.
// `mechanics/design/scan_head.py` (`turn_for_scan`): with the drill in station 6 the turret
// turns to station 4 and nothing comes out.
#[test]
fn a_long_part_is_scanned_in_one_go_with_the_drill_in_the_turret() {
    let dir = folder(&[]);
    let (mut h, lathe) = long_part(intui(&[]), &dir, 90.0, "199");
    h.get_by_label_contains("No tool has to come out: with station 4 at the work");
    // No outside reference: the whole name can be read while it is typed (issue #215)
    let name = h.get_by_label("Name of the part").rect();
    assert!(name.width() > 140.0, "{name:?}");
    picture(&mut h, "long-turn");
    let tool = |l: &Lathe| l.get().status().unwrap_or_else(|e| panic!("{e}")).tool;
    assert!(h.query_by_label("Start the scan").is_none());
    press(&mut h, "Turn the turret");
    let seen = run_out(&mut h, &lathe, 0.05);
    let first = seen.first().map_or(f64::NAN, |s| at(s, Axis::Z));
    assert!(seen.iter().all(|s| (at(s, Axis::Z) - first).abs() < 1e-9));
    assert!((seen.last().map_or(f64::NAN, |s| at(s, Axis::X)) - 65.0).abs() < 1e-6);
    // T5 stands in station 4
    assert_eq!(tool(&lathe), Some(5));
    h.get_by_label_contains("Loosen the hand lever");
    picture(&mut h, "long-push");
    press(&mut h, "The scanner is in front");
    lathe.wait(0.5);
    h.step();
    let p = shown_path(&h, &lathe).unwrap_or_else(|e| panic!("{e}"));
    assert!((p.ahead - 59.5).abs() < 1e-9 && (p.tools_x - 65.0).abs() < 1e-9);
    assert!(
        (p.front - 2.0).abs() < 1e-9 && (p.back + 198.0).abs() < 1e-9,
        "{p:?}"
    );
    picture(&mut h, "long-path");

    // the page remembers the scanner's place over a restart, and nothing else runs
    let mut again = IntuiGui::new(Box::new(lathe.clone()));
    again.machine.set_program_dir(dir.clone());
    let refused = again
        .machine
        .program_page()
        .refuses(&Command::Run { from_line: None });
    assert!(refused.is_some_and(|w| w.contains("stands in front")));

    press(&mut h, "Start the scan");
    let seen = run_out(&mut h, &lathe, 0.2);
    assert!(seen.iter().all(|s| (at(s, Axis::X) - 65.0).abs() < 1e-6));
    assert_eq!(tool(&lathe), Some(5), "the turret stays");
    for _ in 0..4 {
        h.step();
    }
    assert!(!enabled(&h, "Run program"));
    press(&mut h, "The scanner is back");
    let page = h.state().machine.program_page();
    assert_eq!(page.refuses(&Command::Run { from_line: None }), None);
    assert!(!dir.join(".scanner-in-front").exists());
}

// Reference: IntuiCAM's bar stop of this lathe, 46 mm in front of the tool plane: more than the
// 33 mm that may stand anywhere, and not one of the round tools the places are meant for.
#[test]
fn the_bar_stop_comes_out_before_a_long_scan() {
    let dir = folder(&[]);
    let (h, _) = long_part(intui(&[(9, 5, 0.0, "Bar stop")]), &dir, 90.0, "199");
    h.get_by_label("Take out of station 5: T9 Bar stop.");
    assert!(h.query_by_label_contains("Nobody knows how long").is_none());
}

// Reference: the same rule: of two long tools two stations apart only one can pass. A tool
// that stands 33 mm or less in front of T1's tip is in nobody's way.
#[test]
fn a_tool_without_a_free_place_has_to_come_out() {
    let more = [(50, 5, 33.0, "short"), (51, 8, 60.0, "long bar")];
    let dir = folder(&[]);
    let (mut h, lathe) = long_part(intui(&more), &dir, 90.0, "199");
    h.get_by_label_contains("Take out of station 8: T51 long bar.");
    assert!(h.query_by_label_contains("T50").is_none());
    picture(&mut h, "long-take-out");
    press(&mut h, "Turn the turret");
    run_out(&mut h, &lathe, 0.05);
    h.get_by_label_contains("Take out of station 8");
    press(&mut h, "The tools are out, the scanner is in front");
    // the next scan asks again
    press(&mut h, "Back");
    press(&mut h, "The scanner is back");
    press(&mut h, "Scan a part");
    enter(&mut h, "Front face to jaws", "199");
    h.get_by_label_contains("Take out of station 8");
}

// Reference: the same numbers: the slide's end at 160.5 less the beam's 59.5 mm is 101. The
// jaws are at machine Z -100 (`machine.inc`), so the front of a part of 200 mm, the longest
// the lathe turns, is at Z 100 and the beam passes it by 1 mm (issue #160).
#[test]
fn a_part_of_200_mm_is_scanned_in_one_go() {
    let dir = folder(&[]);
    let (mut h, lathe) = long_part(intui(&[]), &dir, 100.0, "200");
    press(&mut h, "Turn the turret");
    run_out(&mut h, &lathe, 0.05);
    press(&mut h, "The scanner is in front");
    lathe.wait(0.5);
    h.step();
    let p = shown_path(&h, &lathe).unwrap_or_else(|e| panic!("{e}"));
    assert!((p.front - 1.0).abs() < 1e-9, "{p:?}");
    picture(&mut h, "200-mm");
}

// Reference: the same numbers: a front face at machine Z 104.5 is 4.5 mm (with 1 mm to
// spare) too far out for 101.
#[test]
fn a_part_out_of_the_scanners_reach_is_refused() {
    let dir = folder(&[]);
    let (h, lathe) = long_part(intui(&[]), &dir, 104.5, "204");
    let why = shown_path(&h, &lathe).err().unwrap_or_default();
    assert!(why.contains("Put the part 5 mm deeper"), "{why}");
    assert!(!enabled(&h, "Start the scan"));
}

// No outside reference: a regression test. Nothing on the page promises a scanner that the
// lathe does not have.
#[test]
fn a_page_without_a_scanner_offers_no_scan() {
    let dir = folder(&[]);
    let lathe = Lathe::new(MockConfig::modulathe_v2());
    let mut gui = IntuiGui::new(Box::new(lathe));
    gui.machine.set_expert(true);
    gui.machine.set_program_dir(dir);
    let mut h = Harness::builder()
        .with_context_setup(design::install)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    press(&mut h, "Program");
    assert!(h.query_by_label("Scan a part").is_none());
}
