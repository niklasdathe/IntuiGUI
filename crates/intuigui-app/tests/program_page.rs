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
    h.get_by_label("Pick a program.");

    press(&mut h, "turn.ngc");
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
    h.get_by_label(&format!(
        "turn.ngc  ·  14 lines  ·  line {}",
        s.program_line
    ));
    press(&mut h, "Continue");
    assert_eq!(state(&mut h).program_state, ProgramState::Running);
    press(&mut h, "Stop program");
    assert_eq!(state(&mut h).program_state, ProgramState::Idle);

    // One line from idle: the program starts held before its first line (as LinuxCNC
    // does); each further press runs one line and holds again.
    press(&mut h, "One line");
    let s = wait(&mut h, "held at start", |s| {
        s.program_state == ProgramState::Paused
    });
    assert_eq!(s.program_line, 0);
    press(&mut h, "One line");
    let s = wait(&mut h, "first line", |s| {
        s.program_state == ProgramState::Paused && s.program_line > 0
    });
    let first = s.program_line;
    press(&mut h, "One line");
    wait(&mut h, "second line", |s| {
        s.program_state == ProgramState::Paused && s.program_line > first
    });
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        h.step();
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        img.save(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/program-page.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }
    press(&mut h, "Stop program");
    assert_eq!(state(&mut h).program_state, ProgramState::Idle);
}
