//! A program run from IntuiGUI's program page on LinuxCNC covers the same ground as the
//! same program run by the sim's own runner (roadmap phase 3.3, differential check).
//!
//! Reference: `runner/run_sim.py` of `linuxcnc-lathe-sim`, which runs the program in its
//! own headless LinuxCNC and reports `ok`, `errors` and the machine X/Z range the tool
//! covered (`observed_{x,z}_{min,max}_mm`, from `linuxcnc.stat.actual_position`). The
//! page run must end without errors, idle, and cover the same range within 0.05 mm
//! (IntuiGUI samples the status every 10 ms; at the program's 2 mm/s feed that is
//! 0.02 mm of travel between samples).
//!
//! The same for a scanned part changed on the page (backlog 8, issue #67): a simulated
//! scan, two smaller diameters and a groove. What the program cuts is checked in IntuiCAM
//! (`crates/intuicam-project/tests/rework.rs`), on LinuxCNC's own positions.
//!
//! And for a part planned on the page from its STEP file (issue #127), for a program made from
//! the form of the cycles page (issue #136), and for the scan itself (issue #75).
//!
//! What takes several steps is tried from the first press to the last: turn, scan and part off
//! (issue #191), and on the Intui lathe the turret that turns before a long scan (issue #205)
//! and the bar pulled out against the stop (issue #199).
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them. Also needs a
//! wgpu driver (Mesa), like the other screen tests.

#[path = "../../intuigui-backend-linuxcnc/tests/common/mod.rs"]
mod common;
mod cycles_form;

use std::path::{Path, PathBuf};
use std::process::Command as Proc;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{env_dirs, python_env, stage_machine, stage_sim, start_sim, start_staged};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuicam_tooling::{ToolKind, ToolLibrary};
use intuigui_app::log::Kind;
use intuigui_app::scan_cycle::{INTUI_AHEAD, ScanPath, Scanner};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_protocol::{
    Axis, Command, Lid, MachineState, MachineStatus, OperatingMode, ProgramState, ToolValues,
};

/// The answer to the bar and the zero, asked before a program runs (issue #221).
const HELD: &str = "It is held like this and the zero is set";

type H = Harness<'static, IntuiGui>;

/// Tolerance on the covered range, mm.
const TOL: f64 = 0.05;

fn programs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../intuigui-controller/tests/reference/conformance")
}

fn status(h: &mut H) -> MachineStatus {
    h.state_mut()
        .machine
        .controller_mut()
        .status()
        .unwrap_or_else(|e| panic!("{e}"))
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
    // the drawing gives way to a taller step one frame later
    h.step();
}

fn axis(s: &MachineStatus, a: Axis) -> f64 {
    s.machine_position
        .iter()
        .find(|(x, _)| *x == a)
        .map(|(_, v)| *v)
        .unwrap_or(f64::NAN)
}

/// The centre drill of IntuiCAM's set of tools for this lathe.
const CENTRE_DRILL: &str = "Centre drill DIN 333 A2.5 <MK2 chuck>";

/// One LinuxCNC at a time.
static ONE: Mutex<()> = Mutex::new(());

fn enter(h: &mut H, label: &str, value: &str) {
    h.get_by_label(label).focus();
    h.step();
    h.get_by_label(label).type_text(value);
    h.step();
    h.step();
}

fn tap(h: &mut H, name: &str) {
    h.get_by_label_contains(name).click();
    h.step();
    h.step();
}

#[test]
fn page_run_covers_what_the_runner_covers() {
    differential(&programs(), &programs().join("turn.ngc"), 0.0, |h| {
        press(h, "turn.ngc");
    });
}

#[test]
fn a_changed_scan_covers_what_the_runner_covers() {
    let scans = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/scans");
    // the jaws' face is 50 mm behind the part's front face
    let g54_z = intuicam_nc::MachineKinematics::MODULATHE_V2_SIM.jaw_face_z_mm + 50.0;
    let expected = scans.join("collar_shaft.ngc.expected");
    // the page saves the changes beside the scan, so it works on a copy
    let dir = std::env::temp_dir().join(format!("intuigui-run-scan-{}", std::process::id()));
    std::fs::create_dir_all(&dir)
        .and_then(|()| {
            std::fs::copy(
                scans.join("collar_shaft.json"),
                dir.join("collar_shaft.json"),
            )
        })
        .unwrap_or_else(|e| panic!("{e}"));
    differential(&dir, &expected, g54_z, |h| {
        press(h, "collar_shaft.json");
        enter(h, "Front face to jaws", "50");
        enter(h, "In the jaws", "25");
        press(h, "Solid");
        press(h, "Material");
        tap(h, "Carbon steel C45");
        press(h, "Held like this");
        for (surface, size) in [("Diameter Ø20.0", "19.6"), ("Diameter Ø19.99", "19 h6")] {
            tap(h, surface);
            enter(h, "New diameter", size);
            press(h, "Change it");
        }
        tap(h, "Diameter Ø20.0");
        press(h, "Groove");
        enter(h, "From the front", "8");
        enter(h, "Width", "4");
        enter(h, "Down to Ø", "16");
        press(h, "Cut this groove");
    });
}

// Reference: the sim's own runner, with its work zero on the new front face. On the page the
// zero is on the scanned face first, and the page moves it (issue #113).
#[test]
fn a_faced_part_runs_from_its_new_front_face() {
    let scans = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/scans");
    let scanned_z = intuicam_nc::MachineKinematics::MODULATHE_V2_SIM.jaw_face_z_mm + 50.0;
    let expected = scans.join("faced_shaft.ngc.expected");
    let dir = std::env::temp_dir().join(format!("intuigui-run-faced-{}", std::process::id()));
    std::fs::create_dir_all(&dir)
        .and_then(|()| {
            std::fs::copy(
                scans.join("collar_shaft.json"),
                dir.join("collar_shaft.json"),
            )
        })
        .unwrap_or_else(|e| panic!("{e}"));
    differential(&dir, &expected, scanned_z - 0.5, |h| {
        let zero = Command::ManualDataInput(format!("G10 L2 P1 X0 Z{scanned_z:.6}"));
        let c = h.state_mut().machine.controller_mut();
        c.command(&zero).unwrap_or_else(|e| panic!("{e}"));
        sleep(Duration::from_millis(300));
        press(h, "collar_shaft.json");
        enter(h, "Front face to jaws", "50");
        enter(h, "In the jaws", "25");
        press(h, "Solid");
        press(h, "Material");
        tap(h, "Carbon steel C45");
        press(h, "Held like this");
        tap(h, "Diameter Ø20.0");
        enter(h, "New diameter", "19.6");
        press(h, "Change it");
        press(h, "Face the front end");
        enter(h, "Take off", "0.5");
        press(h, "Face it");
        press(h, "Move the zero 0.5 mm");
        let t0 = Instant::now();
        while h
            .query_by_label("Put the zero on the front face.")
            .is_some()
        {
            assert!(t0.elapsed() < Duration::from_secs(5), "the zero stays");
            sleep(Duration::from_millis(50));
            h.step();
        }
    });
}

// Reference: the sim's own runner on the text of the path, and the closed form of the way: the
// slide stands 109 mm behind the beam, so with the zero at machine Z 20 it ends at Z 131
// (roadmap 8.1). Only the motion is LinuxCNC's; the profile that arrives is simulated.
#[test]
fn a_scan_covers_what_the_runner_covers() {
    let dir = std::env::temp_dir().join(format!("intuigui-run-cycle-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let path = ScanPath {
        back: -49.0,
        front: 2.0,
        stops: Vec::new(),
        dwell: 0.0,
        rpm: 571.8,
        max_gap: 0.0,
        ahead: INTUI_AHEAD,
        tools_x: 66.0,
        offset: "G54",
    };
    assert!((20.0 + path.front + path.ahead - 131.0).abs() < 1e-9);
    // outside the page's folder
    let ngc = std::env::temp_dir().join(format!("intuigui-cycle-{}.ngc", std::process::id()));
    std::fs::write(&ngc, path.program()).unwrap_or_else(|e| panic!("{e}"));
    differential_from("Start the scan", &dir, &ngc, 20.0, |h| {
        h.state_mut().machine.set_scanner(Scanner::simulated());
        h.step();
        press(h, "Scan a part");
        enter(h, "Front face to jaws", "50");
        enter(h, "Name of the part", "old shaft");
        h.key_press(egui::Key::Enter);
        h.step();
        h.step();
        let status = status(h);
        let cycle = h.state().machine.program_page().cycle();
        let shown = cycle.map(|c| c.path(&status));
        assert_eq!(shown, Some(Ok(path)));
    });
    // without LinuxCNC nothing ran
    let kept = dir.join("old_shaft.json").exists();
    assert!(kept || env_dirs().is_none(), "the profile is kept");
}

/// A folder with the parts, since the page saves the choices for a part beside it.
fn step_folder(name: &str) -> PathBuf {
    let steps = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/steps");
    let dir = std::env::temp_dir().join(format!("intuigui-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir)
        .and_then(|()| {
            for f in ["collar_shaft.step", "slender_shaft.step"] {
                std::fs::copy(steps.join(f), dir.join(f))?;
            }
            Ok(())
        })
        .unwrap_or_else(|e| panic!("{e}"));
    dir
}

fn wait_for(h: &mut H, label: &str) {
    let t0 = Instant::now();
    while h.query_by_label_contains(label).is_none() {
        assert!(t0.elapsed() < Duration::from_secs(120), "no \"{label}\"");
        sleep(Duration::from_millis(50));
        h.step();
    }
    h.step();
    h.step();
}

/// Plans the collar shaft of [`step_folder`] on the page.
fn plan_step(h: &mut H) {
    press(h, "collar_shaft.step");
    wait_for(h, "Plan the part");
    press(h, "Material");
    tap(h, "Carbon steel C45");
    press(h, "Plan the part");
    wait_for(h, "let it stand out 69 mm");
}

// Reference: the same runner, on the program IntuiCAM's command line posted from the same
// STEP file (tests/programs/steps/SOURCE.md). The page finds the set of tools by itself, from
// the tool table LinuxCNC has loaded.
#[test]
fn a_step_part_covers_what_the_runner_covers() {
    let steps = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/steps");
    // the page says: 69 mm out of the jaws, the zero 1 mm behind the front end
    let g54_z = intuicam_nc::MachineKinematics::MODULATHE_V2_SIM.jaw_face_z_mm + 68.0;
    let expected = steps.join("collar_shaft_modulathe.ngc.expected");
    differential(&step_folder("run-step"), &expected, g54_z, |h| {
        plan_step(h);
        h.get_by_label_contains("is zero 1 mm behind the front end");
        let page = h.state().machine.program_page();
        let program = page
            .selected_program()
            .unwrap_or_else(|| panic!("no program"));
        let text = |p: &Path| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(text(program), text(&expected));
        press(h, "It is held like this and the zero is set");
    });
}

// Reference: the same runner, on the program IntuiCAM's command line posted with
// `--tailstock` (tests/programs/steps/SOURCE.md). The program stops for the centre to be run
// in and to be backed off, besides its tool changes by hand (issue #132). This simulated
// lathe has no tailstock in its picture: what is compared is the tool's way.
#[test]
fn a_slender_part_in_the_tailstock_covers_what_the_runner_covers() {
    let steps = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/steps");
    // the page says: 129 mm out of the jaws, the zero 1 mm behind the front end
    let g54_z = intuicam_nc::MachineKinematics::MODULATHE_V2_SIM.jaw_face_z_mm + 128.0;
    let expected = steps.join("slender_shaft_modulathe.ngc.expected");
    differential(&step_folder("run-slender"), &expected, g54_z, |h| {
        let c = h.state_mut().machine.controller_mut();
        let add = Command::AddTool {
            number: 17,
            name: CENTRE_DRILL.into(),
        };
        c.command(&add).unwrap_or_else(|e| panic!("{e}"));
        sleep(Duration::from_millis(500));
        press(h, "slender_shaft.step");
        wait_for(h, "Plan the part");
        press(h, "Material");
        tap(h, "Carbon steel C45");
        press(h, "Tailstock: Not used");
        press(h, "Where it fits");
        press(h, "Back to the set-up");
        press(h, "Plan the part");
        wait_for(h, "let it stand out 129 mm");
        h.get_by_label_contains("Tailstock: keep it clear");
        let page = h.state().machine.program_page();
        let program = page
            .selected_program()
            .unwrap_or_else(|| panic!("no program"));
        let text = |p: &Path| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(text(program), text(&expected));
        press(h, "It is held like this and the zero is set");
    });
}

// Reference: the same runner, on the programs the cycles page makes (issue #136).
#[test]
fn a_program_from_the_form_covers_what_the_runner_covers() {
    // the form says: 40 mm out of the jaws, the zero 1 mm behind the front end
    form_program("pin", 39.0, cycles_form::pin);
}

// Left-hand threads outside and inside, and the grooves they start in (issue #144).
#[test]
fn left_hand_threads_from_the_form_cover_what_the_runner_covers() {
    form_program("left", 49.0, |h| {
        put_in_place(h, "generic-25mm");
        cycles_form::left(h);
    });
}

/// Puts a set of IntuiCAM into LinuxCNC's tool table, under the numbers that are there: the program
/// page starts no program for tools that are not in the machine.
fn put_in_place(h: &mut H, set: &str) {
    let sets = ToolLibrary::builtin();
    let set = sets.into_iter().find(|l| l.id == set);
    let send = |h: &mut H, cmd: Command| {
        let c = h.state_mut().machine.controller_mut();
        c.command(&cmd).unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
        sleep(Duration::from_millis(300));
    };
    send(h, Command::SetMode(OperatingMode::ManualDataInput));
    for t in set.unwrap_or_else(|| panic!("no such set")).tools {
        let plain = t.name.replace('Ø', "D").replace('(', "<").replace(')', ">");
        // (a table's remark may be cut short, and the degree sign is no character for it)
        let name = plain.split('°').next().unwrap_or_default().to_string();
        let number = t.number;
        send(h, Command::RenameTool { number, name });
        // LinuxCNC's documentation, "Lathe Tool Orientation": 2 cuts the outside, 3 a hole's
        // wall, both towards the chuck; a drill has none
        let orientation = match t.kind {
            ToolKind::Drill { .. } | ToolKind::CentreDrill { .. } => 0,
            _ if t.is_internal() => 3,
            _ => 2,
        };
        let values = ToolValues {
            number,
            x_offset: 0.0,
            z_offset: 0.0,
            x_wear: 0.0,
            z_wear: 0.0,
            nose_radius: t.nose_radius(),
            orientation,
        };
        send(h, Command::SetTool(values));
    }
}

/// Fills in the form with `fill` and runs the program, `tests/programs/cycles/NAME.ngc.expected`,
/// with the zero `out` mm in front of the jaws.
fn form_program(name: &str, out: f64, fill: fn(&mut H)) {
    let programs = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/cycles");
    let g54_z = intuicam_nc::MachineKinematics::MODULATHE_V2_SIM.jaw_face_z_mm + out;
    let expected = programs.join(format!("{name}.ngc.expected"));
    // the page keeps the steps beside the programs
    let dir = std::env::temp_dir().join(format!("intuigui-run-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    differential(&dir, &expected, g54_z, |h| {
        fill(h);
        cycles_form::press(h, cycles_form::TAKE);
        let page = h.state().machine.program_page();
        let program = page
            .selected_program()
            .unwrap_or_else(|| panic!("no program"));
        let text = |p: &Path| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(text(program), text(&expected));
    });
}

// Reference: LinuxCNC itself, which refuses to change to a tool that is not in its table.
#[test]
fn a_tool_linuxcnc_does_not_have_is_named_before_the_start() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let (_sim, mut h) = switched_on(&lcnc, &sim, &step_folder("run-missing"));
    for cmd in [
        Command::SetMode(OperatingMode::ManualDataInput),
        Command::RemoveTool(7),
    ] {
        let c = h.state_mut().machine.controller_mut();
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
        sleep(Duration::from_millis(500));
    }
    press(&mut h, "Program");
    plan_step(&mut h);
    h.get_by_label_contains("is not in the machine's tool table. Set them right");
    h.get_by_label_contains("Blocked: T7 (");
    press(&mut h, "It is held like this and the zero is set");
    let run = h.get_by_label("Run program").accesskit_node();
    assert!(run.is_disabled());

    // the program's own tool change
    let c = h.state_mut().machine.controller_mut();
    let _ = c.command(&Command::ManualDataInput("T7 M06 G43".into()));
    let t0 = Instant::now();
    loop {
        h.step();
        let log = h.state().machine.log().entries();
        if log.iter().any(|e| e.text.contains("tool 7 not found")) {
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(10), "{log:?}");
        sleep(Duration::from_millis(100));
    }
}

/// LinuxCNC on the sim, switched on and homed, and the page listing `folder`.
fn switched_on(lcnc: &Path, sim: &Path, folder: &Path) -> (common::Sim, H) {
    let running = start_sim(lcnc, sim, &std::env::temp_dir().join("intuigui-run"));
    (running, screen(lcnc, folder))
}

/// The same with the Intui lathe of the sim.
fn intui_switched_on(lcnc: &Path, sim: &Path, folder: &Path) -> (common::Sim, H) {
    let work = std::env::temp_dir().join("intuigui-run-intui");
    stage_machine(sim, &work, "linuxcncrsh", "intui_lathe");
    let running = start_staged(lcnc, &work, &lcnc.join("bin"));
    (running, screen(lcnc, folder))
}

/// The screen on the LinuxCNC that runs, which it switches on and homes.
fn screen(lcnc: &Path, folder: &Path) -> H {
    let c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let mut gui = IntuiGui::new(Box::new(c));
    gui.machine.set_program_dir(folder.to_path_buf());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        let c = h.state_mut().machine.controller_mut();
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
        sleep(Duration::from_millis(200));
    }
    let t0 = Instant::now();
    while !status(&mut h).homed.iter().all(|(_, x)| *x) {
        assert!(t0.elapsed() < Duration::from_secs(60), "homing timed out");
        sleep(Duration::from_millis(100));
    }
    sleep(Duration::from_millis(500));
    h
}

/// Work zero at machine z `z`.
fn set_zero(h: &mut H, z: f64) {
    for cmd in [
        Command::SetMode(OperatingMode::ManualDataInput),
        Command::ManualDataInput(format!("G10 L2 P1 X0 Z{z:.6}")),
    ] {
        let c = h.state_mut().machine.controller_mut();
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
        sleep(Duration::from_millis(300));
    }
}

/// Follows the program until it has ended or, if `stops`, holds, and presses "Continue" at the
/// stops before. Returns the machine positions on the way.
fn follow(h: &mut H, stops: bool) -> Vec<[f64; 2]> {
    let (t0, mut started, mut way) = (Instant::now(), false, Vec::new());
    loop {
        let s = status(h);
        way.push([axis(&s, Axis::X), axis(&s, Axis::Z)]);
        started |= s.program_state != ProgramState::Idle;
        let late = t0.elapsed() > Duration::from_secs(10);
        if (started || late) && s.program_state == ProgramState::Idle {
            assert!(
                started,
                "nothing ran, from {:?} to {:?}: {:?}",
                way.first(),
                way.last(),
                h.state().machine.log().entries()
            );
            break;
        }
        if s.program_state == ProgramState::Paused {
            h.step();
            h.step();
            if stops {
                break;
            }
            if h.query_by_label("Continue").is_some() {
                press(h, "Continue");
            }
        }
        assert!(t0.elapsed() < Duration::from_secs(300), "no end: {s:?}");
        sleep(Duration::from_millis(10));
        h.state_mut().machine.poll();
    }
    for _ in 0..4 {
        h.step();
    }
    way
}

fn no_errors(h: &H) {
    let log = h.state().machine.log().entries().iter();
    let errors: Vec<_> = log.filter(|e| e.kind != Kind::Message).collect();
    assert!(errors.is_empty(), "{errors:?}");
}

fn enabled(h: &H, label: &str) -> bool {
    !h.get_by_label(label).accesskit_node().is_disabled()
}

/// What LinuxCNC itself says: the tool at the work and the machine position (`linuxcnc.stat`).
fn stat(lcnc: &Path) -> (u32, [f64; 2]) {
    let read = "import linuxcnc as l; s = l.stat(); s.poll(); \
                print(s.tool_in_spindle, *s.actual_position[:3:2])";
    let mut cmd = Proc::new("python3");
    python_env(&mut cmd, lcnc);
    let out = cmd.args(["-c", read]).output();
    let out = out.unwrap_or_else(|e| panic!("{e}")).stdout;
    let out = String::from_utf8_lossy(&out).into_owned();
    let mut n = out
        .split_whitespace()
        .map(|w| w.parse::<f64>().unwrap_or_else(|e| panic!("{out}: {e}")));
    let mut next = || n.next().unwrap_or(f64::NAN);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let tool = next() as u32;
    (tool, [next(), next()])
}

fn halcmd(lcnc: &Path, words: &[&str]) -> String {
    let mut cmd = Proc::new(lcnc.join("bin/halcmd"));
    let out = cmd.arg("-s").args(words).output();
    let out = out.unwrap_or_else(|e| panic!("{e}"));
    assert!(out.status.success(), "halcmd {words:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

// Reference: LinuxCNC itself, which runs the three programs one after the other without an
// error; the texts are those IntuiCAM's command line posts (tests/programs/steps/SOURCE.md),
// and the scan ends where the closed form says (roadmap 8.1). The profile is simulated.
#[test]
fn a_part_is_turned_scanned_and_parted_off() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let read = |p: &Path| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{e}"));
    let picked = |h: &H| {
        let page = h.state().machine.program_page();
        read(
            page.selected_program()
                .unwrap_or_else(|| panic!("no program")),
        )
    };
    let dir = step_folder("run-turn-scan-part");
    let (_sim, mut h) = switched_on(&lcnc, &sim, &dir);
    h.state_mut().machine.set_scanner(Scanner::simulated());
    press(&mut h, "Program");
    plan_step(&mut h);
    // the page says: 69 mm out of the jaws, the zero 1 mm behind the front end
    set_zero(
        &mut h,
        intuicam_nc::MachineKinematics::MODULATHE_V2_SIM.jaw_face_z_mm + 68.0,
    );
    press(&mut h, "It is held like this and the zero is set");
    assert!(h.query_by_label("Part it off").is_none());
    press(&mut h, "Run program");
    follow(&mut h, false);
    h.get_by_label("Measure the part, then part it off.");
    h.get_by_label_contains("The part is turned. Leave it in the chuck");
    let turned = picked(&h);
    no_errors(&h);

    press(&mut h, "Scan the finished part");
    enter(&mut h, "Serial number", "1");
    h.key_press(egui::Key::Enter);
    h.step();
    h.step();
    press(&mut h, "Start the scan");
    let way = follow(&mut h, false);
    wait_for(&mut h, "Part it off");
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        img.save(docs.join("program-scanned-linuxcnc.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }
    // the slide ends 109 mm behind the beam, which ends 2 mm in front of the part
    let end = way.last().map_or(f64::NAN, |w| w[1]);
    let zero = intuicam_nc::MachineKinematics::MODULATHE_V2_SIM.jaw_face_z_mm + 68.0;
    assert!((end - (zero + 2.0 + INTUI_AHEAD)).abs() < 0.05, "{end}");
    no_errors(&h);

    press(&mut h, "Part it off");
    assert_ne!(picked(&h), turned);
    press(&mut h, "Run program");
    let way = follow(&mut h, false);
    // as deep as the program says: this tool leaves a web to be cut by hand
    let deepest = way.iter().fold(f64::INFINITY, |m, w| m.min(w[0]));
    assert!((deepest - 4.15 / 2.0).abs() < TOL, "{deepest}");
    h.get_by_label_contains("Take the part off the machine.");
    assert_eq!(picked(&h), turned);
    assert!(!enabled(&h, "Run program"));
    no_errors(&h);
}

// Reference: `linuxcnc.stat` and the station of the simulated turret (`turret-sim.station`);
// the places are IntuiLATHE's, as in `scan_cycle.rs`: station 4, tool plane at X 65, the beam
// 59.5 mm in front of the tools with the scanner in front.
#[test]
fn the_turret_turns_before_a_long_scan() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let dir = std::env::temp_dir().join(format!("intuigui-run-long-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let (_sim, mut h) = intui_switched_on(&lcnc, &sim, &dir);
    h.state_mut().machine.set_scanner(Scanner::simulated());
    set_zero(&mut h, 90.0);
    press(&mut h, "Program");
    press(&mut h, "Scan a part");
    enter(&mut h, "Front face to jaws", "199");
    enter(&mut h, "Name of the part", "long shaft");
    h.key_press(egui::Key::Enter);
    h.step();
    h.step();
    // the sim's table has the bar stop in the turret too
    h.get_by_label("Take out of station 5: T9 Bar stop.");
    assert!(h.query_by_label_contains("Nobody knows how long").is_none());
    let before = stat(&lcnc);
    press(&mut h, "Turn the turret");
    follow(&mut h, false);
    let (tool, [x, z]) = stat(&lcnc);
    // T5 stands in station 4 (`tool.tbl` of the sim)
    assert_eq!(tool, 5);
    assert_eq!(halcmd(&lcnc, &["getp", "turret-sim.station"]), "4");
    assert!((x - 65.0).abs() < 1e-3 && (z - before.1[1]).abs() < 1e-3);

    press(&mut h, "The tools are out, the scanner is in front");
    sleep(Duration::from_millis(500));
    h.step();
    press(&mut h, "Start the scan");
    let way = follow(&mut h, false);
    let far = |z: f64| way.iter().any(|w| (w[1] - z).abs() < 0.05);
    // the beam from 2 mm in front of the part to 1 mm in front of the jaws
    assert!(
        far(90.0 + 2.0 + 59.5) && far(90.0 - 198.0 + 59.5),
        "{way:?}"
    );
    let (tool, [x, z]) = stat(&lcnc);
    assert_eq!(tool, 5, "the turret stays");
    assert!((x - 65.0).abs() < 1e-3 && (z - 151.5).abs() < 1e-3, "{z}");
    press(&mut h, "The scanner is back");
    no_errors(&h);
}

// Reference: `linuxcnc.stat` and the station of the simulated turret; the place is IntuiLATHE's
// (`mechanics/design/README.md`, "Transport lock of the slides": the tool plane 40 mm in front
// of the jaws at Z -100, X at -32 mm, station 8 at the work).
#[test]
fn the_turret_goes_to_the_place_for_the_transport_bar() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let dir = std::env::temp_dir().join(format!("intuigui-run-park-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let (_sim, mut h) = intui_switched_on(&lcnc, &sim, &dir);
    press(&mut h, "Settings of this screen");
    press(&mut h, "Put the transport bar in");
    press(&mut h, "Go to the place for the bar");
    follow(&mut h, false);
    wait_for(&mut h, "Put the red bar in");
    press(&mut h, "Move the bar into the chuck");
    let way = follow(&mut h, false);
    wait_for(&mut h, "Close the chuck on the bar");
    let (_, [x, z]) = stat(&lcnc);
    assert!(
        (x + 32.0).abs() < 1e-3 && (z + 60.0).abs() < 1e-3,
        "{x} {z}"
    );
    assert_eq!(halcmd(&lcnc, &["getp", "turret-sim.station"]), "8");
    // the bar goes in along the axis
    assert!(way.iter().all(|[x, _]| (x + 32.0).abs() < 1e-3));
    no_errors(&h);
    press(&mut h, "The bar is in, switch the machine off");
    let t0 = Instant::now();
    while status(&mut h).state == MachineState::On {
        assert!(t0.elapsed() < Duration::from_secs(5), "still on");
        sleep(Duration::from_millis(50));
    }
}

// Reference: LinuxCNC, whose program folder (`PROGRAM_PREFIX`) is the page's: it runs a program
// from a USB stick with the file that it calls (issue #176).
#[test]
fn a_program_from_a_stick_runs_with_the_file_it_calls() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let dir = std::env::temp_dir().join(format!("intuigui-run-calls-{}", std::process::id()));
    let (programs, usb) = (dir.join("programs"), dir.join("INTUI"));
    for (file, text) in [
        (programs.join("Shafts/old.ngc"), "M2\n"),
        (
            usb.join("rings.ngc"),
            "G21 G18 G7 G90 G54\no<ring> call [10]\no<ring> call [20]\nM2\n",
        ),
        (
            usb.join("RING.NGC"),
            "o<ring> sub\nG0 X30 Z-#1\no<ring> endsub\nM2\n",
        ),
    ] {
        std::fs::create_dir_all(file.parent().unwrap_or(&dir))
            .and_then(|()| std::fs::write(&file, text))
            .unwrap_or_else(|e| panic!("{e}"));
    }
    let work = std::env::temp_dir().join("intuigui-run");
    stage_sim(&sim, &work, "linuxcncrsh");
    let ini = work.join("m.ini");
    let text = std::fs::read_to_string(&ini).unwrap_or_else(|e| panic!("{e}"));
    let text: Vec<String> = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("PROGRAM_PREFIX"))
        .map(|l| match l.trim() {
            "[DISPLAY]" => format!("{l}\nPROGRAM_PREFIX = {}", programs.display()),
            _ => l.into(),
        })
        .collect();
    std::fs::write(&ini, text.join("\n")).unwrap_or_else(|e| panic!("{e}"));
    let _sim = start_staged(&lcnc, &work, &lcnc.join("bin"));
    let mut h = screen(&lcnc, &programs);
    let sticks = intuigui_app::stick::Sticks::default();
    h.state_mut().machine.set_sticks(sticks.clone());
    if let Ok(mut l) = sticks.lock() {
        l.push(intuigui_app::stick::Stick {
            name: "INTUI".into(),
            folder: Some(usb),
        });
    }
    press(&mut h, "Program");
    // LinuxCNC does not look below its program folder
    press(&mut h, "Shafts");
    press(&mut h, "USB stick: INTUI");
    wait_for(&mut h, "rings.ngc");
    press(&mut h, "rings.ngc");
    // until the copy is there, the page asks for the bar of the program that was open before
    wait_for(&mut h, "rings.ngc is copied.");
    press(&mut h, HELD);
    press(&mut h, "Run program");
    let way = follow(&mut h, false);
    let [x, z] = way.last().copied().unwrap_or_default();
    assert!(
        (x - 15.0).abs() < 1e-3 && (z + 20.0).abs() < 1e-3,
        "{x} {z}"
    );
    no_errors(&h);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: IntuiCAM's program for the Intui lathe (`tests/programs/steps/SOURCE.md`) and what
// the sim's own test reads from LinuxCNC (`test_live_bar_pulled_out_against_the_stop`): the
// stop stands on the axis, 69 mm in front of the jaws at Z -100, also while the lid is open.
// There the slide is pushed away by jogging it; IntuiCAM's program allows 0.05 mm.
#[test]
fn the_bar_is_pulled_out_against_the_stop() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let dir = std::env::temp_dir().join(format!("intuigui-run-bar-{}", std::process::id()));
    let steps = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/steps");
    let posted = steps.join("collar_shaft_bar_stop.ngc.expected");
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::copy(posted, dir.join("bar.ngc")))
        .unwrap_or_else(|e| panic!("{e}"));
    let (_sim, mut h) = intui_switched_on(&lcnc, &sim, &dir);
    // the part stands 68 mm out, the bar 1 mm more to be faced
    set_zero(&mut h, -100.0 + 68.0);
    press(&mut h, "Program");
    press(&mut h, "bar.ngc");
    press(&mut h, HELD);
    press(&mut h, "Run program");
    follow(&mut h, true);
    // the first stop, before anything moves
    assert_ne!(stat(&lcnc).0, 9);
    h.get_by_label_contains("Station 5 must hold T9 Bar stop.");
    press(&mut h, "Continue");
    follow(&mut h, true);

    let stands = |when: &str| {
        let (tool, [x, z]) = stat(&lcnc);
        let there = x.abs() < 1e-3 && (z + 100.0 - 69.0).abs() < 1e-3;
        assert!(tool == 9 && there, "{when}: T{tool} {x} {z}");
    };
    let lid = |h: &mut H, wanted: Lid| {
        let t0 = Instant::now();
        while status(h).lid != Some(wanted) {
            assert!(t0.elapsed() < Duration::from_secs(20), "{wanted:?}");
            sleep(Duration::from_millis(50));
        }
        h.step();
        h.step();
    };
    stands("ended");
    h.get_by_label("Unlock the lid and open it to pull the bar out.");
    press(&mut h, "Unlock lid");
    halcmd(&lcnc, &["setp", "lid-sim.open", "1"]);
    lid(&mut h, Lid::Open);
    stands("open");
    h.get_by_label_contains("Pull the bar out to the stop, 69 mm out of the jaws.");
    assert!(!enabled(&h, "Run program"));
    halcmd(&lcnc, &["setp", "lid-sim.open", "0"]);
    lid(&mut h, Lid::Locked);
    stands("shut");
    h.get_by_label_contains("Then press Run program.");
    // pushed by 0.5 mm the program refuses, back in its place it goes on
    let push = |h: &mut H, by: f64| {
        let z = axis(&status(h), Axis::Z);
        for cmd in [
            Command::SetMode(OperatingMode::ManualDataInput),
            Command::ManualDataInput(format!("G53 G0 Z{:.6}", z + by)),
        ] {
            let c = h.state_mut().machine.controller_mut();
            c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
            sleep(Duration::from_millis(500));
        }
        h.step();
        h.step();
    };
    push(&mut h, 0.5);
    press(&mut h, "Run program");
    let t0 = Instant::now();
    let told = "The stop was pushed away by 0.50 mm";
    while h.query_by_label_contains(told).is_none() {
        assert!(t0.elapsed() < Duration::from_secs(20), "it is not refused");
        sleep(Duration::from_millis(100));
        h.step();
    }
    assert_eq!(status(&mut h).program_state, ProgramState::Idle);
    push(&mut h, -0.5);
    stands("back");
    press(&mut h, "Run program");
    // along Z first, with the bar still in front of the stop, then the first turning tool
    let (t0, mut off) = (Instant::now(), None);
    while status(&mut h).tool != Some(1) {
        let s = status(&mut h);
        if axis(&s, Axis::X) > 1e-3 {
            off.get_or_insert(axis(&s, Axis::Z));
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "{s:?}");
        sleep(Duration::from_millis(10));
    }
    assert!(
        off.is_some_and(|z| (z - (-32.0 + 6.0)).abs() < 1e-3),
        "{off:?}"
    );
    let log = h.state().machine.log().entries().iter();
    let errors: Vec<_> = log.filter(|e| e.kind != Kind::Message).collect();
    assert!(
        matches!(errors[..], [e] if e.text.contains("THE STOP WAS PUSHED 0.50 MM")),
        "{errors:?}"
    );
    h.step();
    press(&mut h, "Stop program");
}

/// Runs `ngc` with the sim's runner, then what `pick` picks on the page listing `folder`,
/// with work zero at machine z `g54_z`, and compares the ranges.
fn differential(folder: &Path, ngc: &Path, g54_z: f64, pick: impl FnOnce(&mut H)) {
    differential_from("Run program", folder, ngc, g54_z, pick);
}

/// [`differential`] for a program that the button `start` starts.
fn differential_from(
    start: &str,
    folder: &Path,
    ngc: &Path,
    g54_z: f64,
    pick: impl FnOnce(&mut H),
) {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    // the simulator's table has no centre drill, which work held in the tailstock needs
    let tools = std::env::temp_dir().join(format!("intuigui-run-{}.tbl", std::process::id()));
    let table = std::fs::read_to_string(sim.join("configs/modulathe_v2/tool.tbl"))
        .unwrap_or_else(|e| panic!("{e}"));
    let table = format!(
        "{}\nT17 P17 X0 Z0 D0 Q0 ;{CENTRE_DRILL}\n",
        table.trim_end()
    );
    std::fs::write(&tools, table).unwrap_or_else(|e| panic!("{e}"));
    let out = Proc::new("python3")
        .arg(sim.join("runner/run_sim.py"))
        .arg("--linuxcnc-dir")
        .arg(&lcnc)
        .arg("--ini")
        .arg(sim.join("configs/modulathe_v2/modulathe_v2_headless.ini"))
        .arg("--ngc")
        .arg(ngc)
        .arg("--tool-table")
        .arg(&tools)
        .args(["--g54-x", "0", "--g54-z", &format!("{g54_z:.6}")])
        .args(["--feed-override", "100", "--timeout", "300"])
        .output()
        .unwrap_or_else(|e| panic!("run_sim.py: {e}"));
    let r: serde_json::Value =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("run_sim.py output: {e}"));
    assert_eq!(r["ok"], true, "runner: {r}");
    let want = |k: &str| {
        r[k].as_f64()
            .unwrap_or_else(|| panic!("runner gives no {k}"))
    };

    let (_sim, mut h) = switched_on(&lcnc, &sim, folder);
    let zero = format!("G10 L2 P1 X0 Z{g54_z:.6}");
    for cmd in [
        Command::SetMode(OperatingMode::ManualDataInput),
        Command::ManualDataInput(zero),
    ] {
        let c = h.state_mut().machine.controller_mut();
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
        sleep(Duration::from_millis(300));
    }
    press(&mut h, "Program");
    pick(&mut h);
    // a planned or scanned part has asked for the bar already
    if h.query_by_label(HELD).is_some() {
        press(&mut h, HELD);
    }
    // said at once, not after the time for the run
    let may_run = !h.get_by_label(start).accesskit_node().is_disabled();
    let problems = h.state().machine.program_page().tool_problems();
    let problems: Vec<String> = problems.iter().map(ToString::to_string).collect();
    assert!(may_run, "the page does not start it: {problems:#?}");
    // the runner counts the place it starts from; a program whose first block moves has left it
    // before the page's first look
    let s = status(&mut h);
    let (x, z) = (axis(&s, Axis::X), axis(&s, Axis::Z));
    let (mut x0, mut x1, mut z0, mut z1) = (x, x, z, z);
    press(&mut h, start);
    let t0 = Instant::now();
    let mut started = false;
    let mut asked: Vec<String> = Vec::new();
    loop {
        let s = status(&mut h);
        let (x, z) = (axis(&s, Axis::X), axis(&s, Axis::Z));
        x0 = x0.min(x);
        x1 = x1.max(x);
        z0 = z0.min(z);
        z1 = z1.max(z);
        started |= s.program_state != ProgramState::Idle;
        if started && s.program_state == ProgramState::Idle {
            break;
        }
        // a stop for the operator to change the tool (M00)
        if s.program_state == ProgramState::Paused {
            h.step();
            h.step();
            if h.query_by_label("Continue").is_some() {
                // the state bar, not the program's own line, which starts with a bracket
                let text = |n: &egui_kittest::Node| {
                    let n = n.accesskit_node();
                    n.label().or(n.value()).map(|t| t.to_string())
                };
                eprintln!("stopped after line {}", s.program_line);
                asked.extend(
                    h.query_all_by_label_contains("LOAD T")
                        .filter_map(|n| text(&n))
                        .filter(|t| t.starts_with("LOAD T")),
                );
                press(&mut h, "Continue");
            }
        }
        assert!(
            t0.elapsed() < Duration::from_secs(300),
            "program did not end: {s:?}, {:?}",
            h.state().machine.log().entries()
        );
        sleep(Duration::from_millis(10));
    }
    // Reference: the comments before the program's own stops, in order (issue #110)
    let text = std::fs::read_to_string(ngc).unwrap_or_else(|e| panic!("{e}"));
    let loads: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("(LOAD ")?.split_whitespace().next())
        .collect();
    let named: Vec<&str> = asked
        .iter()
        .filter_map(|a| a.split_whitespace().nth(1))
        .collect();
    assert_eq!(named, loads, "the page asked for {asked:?}");
    h.step();
    h.step();
    // the runner ran the program to its end, and so says the scanned part's record (#106)
    let page = h.state().machine.program_page();
    if let Some(scan) = page.scan().filter(|_| start == "Run program") {
        let ends: Vec<_> = scan.cuts().iter().map(|c| c.end).collect();
        assert_eq!(ends, [intuigui_app::scan::CutEnd::Finished]);
    }
    let errors: Vec<_> = h
        .state()
        .machine
        .log()
        .entries()
        .iter()
        .filter(|e| e.kind != Kind::Message)
        .cloned()
        .collect();
    assert!(errors.is_empty(), "the page run logged {errors:?}");
    for (name, got, k) in [
        ("x min", x0, "observed_x_min_mm"),
        ("x max", x1, "observed_x_max_mm"),
        ("z min", z0, "observed_z_min_mm"),
        ("z max", z1, "observed_z_max_mm"),
    ] {
        let w = want(k);
        eprintln!("{name}: page {got:.4}, runner {w:.4}");
        assert!((got - w).abs() <= TOL, "{name}: page {got}, runner {w}");
    }
}
