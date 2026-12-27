//! The program page on LinuxCNC (roadmap phase 3.3): pick a program, run, pause, step
//! and stop it from the page, and after each press IntuiGUI's state, file and program
//! line equal LinuxCNC's own.
//!
//! Reference: `linuxcnc.stat` (LinuxCNC manual, "Python Interface": `state`, `paused`,
//! `file`, `motion_line`), read by the LinuxCNC backend's `tests/oracle/stat.py`, on the
//! ModuLathe v2 of `linuxcnc-lathe-sim`.
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them. Also needs a
//! wgpu driver (Mesa), like the other screen tests.

#[path = "../../intuigui-backend-linuxcnc/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::process::Command as Proc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{compare, env_dirs, python_env, start_sim};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_protocol::{Command, MachineStatus, OperatingMode, ProgramState};

/// The answer to the bar and the zero, asked before a program runs (issue #221).
const HELD: &str = "It is held like this and the zero is set";

type H = Harness<'static, IntuiGui>;

fn oracle(lcnc: &Path) -> serde_json::Value {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../intuigui-backend-linuxcnc/tests/oracle/stat.py");
    let mut cmd = Proc::new("python3");
    cmd.arg(script).arg("XZ");
    python_env(&mut cmd, lcnc);
    let out = cmd.output().unwrap_or_else(|e| panic!("oracle: {e}"));
    serde_json::from_slice(&out.stdout).unwrap_or_default()
}

fn status(h: &mut H) -> MachineStatus {
    h.state_mut()
        .machine
        .controller_mut()
        .status()
        .unwrap_or_else(|e| panic!("{e}"))
}

/// Step the page until `pred` holds and the machine stands still, then read status.
fn settle(h: &mut H, what: &str, pred: impl Fn(&MachineStatus) -> bool) -> MachineStatus {
    let t0 = Instant::now();
    let mut last = status(h);
    loop {
        sleep(Duration::from_millis(100));
        h.step();
        let s = status(h);
        if pred(&s)
            && s.machine_position == last.machine_position
            && s.velocity.unwrap_or(0.0) == 0.0
        {
            sleep(Duration::from_millis(300));
            h.step();
            return status(h);
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out: {what}");
        last = s;
    }
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

/// State, file and program line all equal LinuxCNC's.
fn check(step: &str, s: &MachineStatus, o: &serde_json::Value) {
    compare(step, s, o);
    assert_eq!(
        u64::from(s.program_line),
        o["program_line"].as_u64().unwrap_or(u64::MAX),
        "{step}: program line"
    );
}

#[test]
fn program_page_matches_linuxcnc() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let _sim = start_sim(&lcnc, &sim, &std::env::temp_dir().join("intuigui-program"));
    let c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let dir: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../intuigui-controller/tests/reference/conformance");
    let mut gui = IntuiGui::new(Box::new(c));
    gui.machine.set_expert(true);
    gui.machine.set_program_dir(dir);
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
    settle(&mut h, "homed", |s| s.homed.iter().all(|(_, x)| *x));

    press(&mut h, "Program");
    press(&mut h, "turn.ngc");
    press(&mut h, HELD);
    press(&mut h, "Run program");
    let t0 = Instant::now();
    while status(&mut h).program_line < 6 {
        assert!(
            t0.elapsed() < Duration::from_secs(60),
            "program did not start"
        );
        sleep(Duration::from_millis(50));
        h.step();
    }
    press(&mut h, "Pause");
    let s = settle(&mut h, "paused", |s| {
        s.program_state == ProgramState::Paused
    });
    check("paused", &s, &oracle(&lcnc));
    h.get_by_label_contains(&format!("line {} of 14", s.program_line));
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
        img.save(out.join("program-page-linuxcnc.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }

    // Single block while paused: one more line, then held again.
    let before = s.program_line;
    press(&mut h, "One line");
    let s = settle(&mut h, "one line", |s| {
        s.program_state == ProgramState::Paused && s.program_line > before
    });
    check("one line", &s, &oracle(&lcnc));

    press(&mut h, "Continue");
    let s = settle(&mut h, "finished", |s| {
        s.program_state == ProgramState::Idle
    });
    check("finished", &s, &oracle(&lcnc));

    // One line from idle: LinuxCNC holds before the first line, and the first presses
    // may only read ahead; `stat.paused` throughout (issue #39) and `stat.motion_line`
    // stays 0 until the tool actually moves (issue #43). Check both state and program_line
    // on every press: first directly after `turn.ngc` ended at X34 Z5 (so line 4
    // `G0 X34 Z5` makes no motion), then from X40 Z20 (so line 4 moves).
    // The page starts nothing after a run to the end until a new bar is in (issue #218).
    assert!(h.query_by_label("Run program").is_none());
    press(&mut h, "A new bar is in");
    press(&mut h, HELD);
    for (tag, move_away) in [("at target", false), ("away", true)] {
        if move_away {
            for cmd in [
                Command::SetMode(OperatingMode::ManualDataInput),
                Command::ManualDataInput("G7 G0 X40 Z20".into()),
            ] {
                let c = h.state_mut().machine.controller_mut();
                c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
            }
            settle(&mut h, "moved away", |s| {
                (s.machine_position[1].1 - 20.0).abs() < 1e-3
            });
            let c = h.state_mut().machine.controller_mut();
            c.command(&Command::SetMode(OperatingMode::Automatic))
                .unwrap_or_else(|e| panic!("{e}"));
        }
        let start = status(&mut h);
        let mut moved = false;
        for i in 0..6 {
            press(&mut h, "One line");
            sleep(Duration::from_millis(500));
            let s = settle(&mut h, "one line", |s| {
                s.program_state == ProgramState::Paused
            });
            let o = oracle(&lcnc);
            check(&format!("one line {i} from idle ({tag})"), &s, &o);
            if s.machine_position != start.machine_position {
                moved = true;
                break;
            }
        }
        assert!(
            moved,
            "six single steps from idle ({tag}) never moved the tool"
        );
        h.get_by_label("Continue");
        press(&mut h, "Stop program");
        let s = settle(&mut h, "stopped", |s| s.program_state == ProgramState::Idle);
        check(&format!("stopped ({tag})"), &s, &oracle(&lcnc));
    }
}
