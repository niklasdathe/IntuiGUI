//! The program page (roadmap phase 3.3) driven like an operator would, on the mock.
//!
//! Reference: the run, pause, single-step and stop behaviour LinuxCNC shows on the sim
//! (`program_page_live.rs` checks the same presses against `linuxcnc.stat`), which the
//! mock reproduces. After each press, the controller's own state is checked.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/program-page.png`.

use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Command, MachineStatus, ProgramState};

/// The answer to the bar and the zero, asked before a program runs (issue #221).
const HELD: &str = "It is held like this and the zero is set";

type H = Harness<'static, IntuiGui>;

fn programs() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../intuigui-controller/tests/reference/conformance")
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

fn state(h: &mut H) -> MachineStatus {
    h.state_mut()
        .machine
        .controller_mut()
        .status()
        .unwrap_or_else(|e| panic!("{e}"))
}

fn wait(h: &mut H, what: &str, pred: impl Fn(&MachineStatus) -> bool) -> MachineStatus {
    for _ in 0..100 {
        sleep(Duration::from_millis(50));
        h.step();
        let s = state(h);
        if pred(&s) {
            return s;
        }
    }
    panic!("timed out: {what}");
}

#[test]
fn pick_run_pause_step_and_stop_a_program() {
    let mut gui = IntuiGui::new(Box::new(MockLathe::new(MockConfig::modulathe_v2())));
    gui.machine.set_expert(true);
    gui.machine.set_program_dir(programs());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    press(&mut h, "Program");

    // Before the machine is ready the page says why it cannot run.
    h.get_by_label("Switch the machine on first.");
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        let c = h.state_mut().machine.controller_mut();
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
    }
    wait(&mut h, "homed", |s| s.homed.iter().all(|(_, x)| *x));
    press(&mut h, "turn.ngc");
    press(&mut h, HELD);
    h.get_by_label("G21 G18 G90 G7 G94");
    press(&mut h, "Run program");
    let s = wait(&mut h, "running", |s| s.program_line >= 6);
    assert_eq!(s.program_state, ProgramState::Running);
    let file = std::fs::canonicalize(programs().join("turn.ngc")).unwrap_or_default();
    assert_eq!(
        s.program.as_deref(),
        Some(file.display().to_string().as_str())
    );
    press(&mut h, "Pause");
    let s = wait(&mut h, "paused", |s| {
        s.program_state == ProgramState::Paused
    });
    // The highlighted line is the one the machine reports.
    h.get_by_label_contains(&format!("line {} of 14", s.program_line));
    press(&mut h, "Continue");
    assert_eq!(state(&mut h).program_state, ProgramState::Running);
    press(&mut h, "Stop program");
    assert_eq!(state(&mut h).program_state, ProgramState::Idle);

    // One line from idle, as LinuxCNC does it: held before the first line, then a
    // step that only reads ahead, then one motion line per press; paused throughout.
    let mut lines = Vec::new();
    for _ in 0..4 {
        press(&mut h, "One line");
        sleep(Duration::from_millis(100));
        let s = wait(&mut h, "held", |s| {
            s.program_state == ProgramState::Paused && s.velocity.unwrap_or(0.0) == 0.0
        });
        lines.push(s.program_line);
    }
    assert_eq!(lines, vec![0, 0, 4, 5]);
    h.get_by_label("Continue");
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        h.step();
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        img.save(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/program-page.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }
    press(&mut h, "Stop program");
    assert_eq!(state(&mut h).program_state, ProgramState::Idle);
}

// Reference: ISO 9241-110:2020 "self-descriptiveness" (clause number unverified): from homing to
// the next bar the page says what comes next, and what ran to its end does not start again on
// the part it made (issue #218).
#[test]
fn the_page_says_what_comes_next_after_homing_and_after_a_part() {
    let dir = std::env::temp_dir().join(format!("intuigui-next-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let text = "G21 G18 G90 G7 G94\nS500 M3\nG0 X20 Z1\nF3000\nG1 Z-5\nG0 X30\nM5\nM2\n";
    std::fs::write(dir.join("pin.ngc"), text).unwrap_or_else(|e| panic!("{e}"));
    let mut gui = IntuiGui::new(Box::new(MockLathe::new(MockConfig::modulathe_v2())));
    gui.machine.set_program_dir(dir.clone());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    let shot = |h: &mut Harness<'static, IntuiGui>, name: &str| {
        if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
            let to = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/issues/218");
            std::fs::create_dir_all(&to).unwrap_or_else(|e| panic!("{e}"));
            let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
            img.save(to.join(name))
                .unwrap_or_else(|e| panic!("save: {e}"));
        }
    };
    h.step();
    for b in ["Reset emergency stop", "Switch on"] {
        press(&mut h, b);
        assert!(h.query_by_label("Choose a part").is_none());
    }
    press(&mut h, "Home all axes");
    wait(&mut h, "homed", |s| s.homed.iter().all(|(_, x)| *x));
    h.step();
    h.get_by_label("Next: choose a part.");
    shot(&mut h, "homed.png");
    press(&mut h, "Choose a part");
    press(&mut h, "pin.ngc");
    press(&mut h, HELD);
    press(&mut h, "Run program");
    wait(&mut h, "running", |s| s.program_line >= 3);
    wait(&mut h, "done", |s| s.program_state == ProgramState::Idle);
    h.step();
    h.step();
    h.get_by_label_contains("Finished in 0:0");
    assert!(h.query_by_label("Run program").is_none());
    shot(&mut h, "finished.png");
    press(&mut h, "A new bar is in");
    assert!(h.query_by_label_contains("Finished in").is_none());
    press(&mut h, HELD);
    press(&mut h, "Run program");
    assert_eq!(state(&mut h).program_state, ProgramState::Running);
    std::fs::remove_dir_all(dir).unwrap_or_else(|e| panic!("{e}"));
}

// No outside reference: a regression test of issue #220. With files in the folder the page does
// not come up empty: the one open before the restart, else the newest, and nothing moves.
#[test]
fn the_last_file_or_the_newest_opens_by_itself() {
    let dir = std::env::temp_dir().join(format!("intuigui-newest-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("Shafts")).unwrap_or_else(|e| panic!("{e}"));
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|e| panic!("{e}"));
    let now = std::time::SystemTime::now();
    // the two programs of the newest job are written one after the other
    for (name, age) in [
        ("old.ngc", 500),
        ("Shafts/older.ngc", 900),
        ("pin.ngc", 61),
        ("pin_op2.ngc", 60),
    ] {
        let write = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(dir.join(name))?;
            std::io::Write::write_all(&mut f, b"G21 G18 G90 G7 G94\nG0 X20 Z1\nM2\n")?;
            f.set_modified(now - Duration::from_secs(age))
        };
        write().unwrap_or_else(|e| panic!("{e}"));
    }
    let settings = dir.join("intuigui.json");
    let start = || {
        let mut gui = IntuiGui::new(Box::new(MockLathe::new(MockConfig::modulathe_v2())));
        gui.keep_settings(settings.clone());
        gui.machine.set_program_dir(dir.clone());
        let mut h = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .with_context_setup(design::install)
            .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
        h.step();
        press(&mut h, "Program");
        h
    };
    let picked = |h: &H| {
        h.state()
            .machine
            .program_page()
            .picked()
            .map(Path::to_path_buf)
    };
    let mut h = start();
    assert_eq!(picked(&h), Some(dir.join("pin.ngc")));
    assert_eq!(state(&mut h).program, None);
    press(&mut h, "Shafts");
    press(&mut h, "older.ngc");
    drop(h);
    let h = start();
    assert_eq!(picked(&h), Some(dir.join("Shafts/older.ngc")));
    // listed, since the page shows its folder
    assert!(h.query_all_by_label("older.ngc").count() > 0);
    drop(h);
    // taken away meanwhile
    std::fs::remove_file(dir.join("Shafts/older.ngc")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(picked(&start()), Some(dir.join("pin.ngc")));
    std::fs::remove_dir_all(dir).unwrap_or_else(|e| panic!("{e}"));
}
