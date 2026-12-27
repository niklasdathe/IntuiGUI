//! What the program page says about plain programs, against what LinuxCNC does with them
//! (roadmap 3.3, issue #148).
//!
//! Reference: LinuxCNC on the ModuLathe v2 of `linuxcnc-lathe-sim`. Every program the page
//! blocks is handed to LinuxCNC past the page: it must report an error and stop, on the line
//! the page names where its message has one. Every program the page lets start runs to its end
//! without an error.
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them.

#[path = "../../intuigui-backend-linuxcnc/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{env_dirs, start_sim};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::log::Kind;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_protocol::{Command, MachineStatus, OperatingMode, ProgramState, ToolValues};

/// The answer to the bar and the zero, asked before a program runs (issue #221).
const HELD: &str = "It is held like this and the zero is set";

type H = Harness<'static, IntuiGui>;

fn plain() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/plain")
}

/// More of what an operator writes (issue #151).
fn kinds() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/kinds")
}

fn status(h: &mut H) -> MachineStatus {
    let c = h.state_mut().machine.controller_mut();
    c.status().unwrap_or_else(|e| panic!("{e}"))
}

fn send(h: &mut H, commands: &[Command]) {
    for cmd in commands {
        let c = h.state_mut().machine.controller_mut();
        c.command(cmd).unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
        sleep(Duration::from_millis(200));
    }
}

fn press(h: &mut H, label: &str) {
    // a file that is open is named twice: in the list and over its lines
    h.get_by_role_and_label(egui::accesskit::Role::Button, label)
        .click();
    h.step();
    h.step();
}

fn enabled(h: &H, label: &str) -> bool {
    !h.get_by_label(label).accesskit_node().is_disabled()
}

/// Waits until the machine is idle and stands still.
fn at_rest(h: &mut H, what: &str) {
    let t0 = Instant::now();
    let mut calm = 0;
    while calm < 5 {
        sleep(Duration::from_millis(100));
        h.step();
        let s = status(h);
        let rest = s.program_state == ProgramState::Idle && s.velocity.unwrap_or(0.0) == 0.0;
        calm = if rest { calm + 1 } else { 0 };
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out: {what}");
    }
}

fn errors(h: &H, from: usize) -> Vec<String> {
    let all = h.state().machine.log().entries();
    let new = all[from..].iter().filter(|e| e.kind == Kind::Error);
    new.map(|e| e.text.trim().to_string()).collect()
}

/// Picks `file`; the page must block it, and LinuxCNC must stop it.
fn blocked(h: &mut H, file: &str, says: &str, line: Option<u32>) {
    press(h, file);
    h.get_by_label_contains(&format!("Blocked: {says}"));
    assert!(!enabled(h, "Run program"), "{file}");
    let from = h.state().machine.log().entries().len();
    let dir = if plain().join(file).exists() {
        plain()
    } else {
        kinds()
    };
    let path = std::fs::canonicalize(dir.join(file)).unwrap_or_default();
    send(
        h,
        &[
            Command::SetMode(OperatingMode::Automatic),
            Command::OpenProgram(path.display().to_string()),
            Command::Run { from_line: None },
        ],
    );
    at_rest(h, file);
    let errors = errors(h, from);
    eprintln!("{file}: {errors:?}");
    assert!(!errors.is_empty(), "{file}: LinuxCNC ran it");
    if let Some(line) = line {
        let named = format!("line {line} ");
        assert!(
            errors.iter().any(|e| e.contains(&named)),
            "{file}: not {named:?} in {errors:?}"
        );
    }
}

/// Picks `file` and runs it from the page to its end.
fn runs(h: &mut H, file: &str, says: &str) {
    press(h, file);
    h.get_by_label_contains(says);
    let from = h.state().machine.log().entries().len();
    press(h, HELD);
    press(h, "Run program");
    at_rest(h, file);
    assert_eq!(errors(h, from), Vec::<String>::new(), "{file}");
}

#[test]
fn linuxcnc_stops_what_the_page_blocks_and_runs_the_rest() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let _sim = start_sim(&lcnc, &sim, &std::env::temp_dir().join("intuigui-readback"));
    let c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let mut gui = IntuiGui::new(Box::new(c));
    gui.machine.set_program_dir(plain());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    let on = [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ];
    send(&mut h, &on);
    let t0 = Instant::now();
    while !status(&mut h).homed.iter().all(|(_, x)| *x) {
        assert!(t0.elapsed() < Duration::from_secs(60), "not homed");
        sleep(Duration::from_millis(100));
    }
    press(&mut h, "Program");
    at_rest(&mut h, "homed");

    runs(&mut h, "fine.ngc", "No problem found.");
    let path = std::fs::canonicalize(plain().join("fine.ngc")).unwrap_or_default();
    assert_eq!(status(&mut h).program, Some(path.display().to_string()));
    runs(&mut h, "warnings.ngc", "3 warnings");
    h.state_mut().machine.set_program_dir(kinds());
    h.step();
    runs(
        &mut h,
        "block_delete.ngc",
        "This program could not be checked.",
    );
    runs(&mut h, "subroutine.ngc", "No problem found.");
    runs(&mut h, "start_modes.ngc", "No problem found.");
    blocked(
        &mut h,
        "past_loop.ngc",
        "Check the zero point: line 5 goes 13 mm past the upper X",
        Some(5),
    );
    blocked(
        &mut h,
        "past_inch.ngc",
        "Check the zero point: line 4 goes 9.2 mm past the upper X",
        Some(4),
    );
    h.state_mut().machine.set_program_dir(plain());
    h.step();
    blocked(
        &mut h,
        "past_x.ngc",
        "Check the zero point: line 6 goes 133 mm past the upper X",
        Some(6),
    );
    blocked(
        &mut h,
        "past_arc.ngc",
        "Check the zero point: line 5 goes 9.056 mm past the upper X",
        None,
    );
    blocked(&mut h, "no_tool.ngc", "Line 5 calls T77", None);

    // the same program, stopped by the zero point and then by the tool's offset
    let mdi = |b: &str| Command::ManualDataInput(b.into());
    let typed = Command::SetMode(OperatingMode::ManualDataInput);
    send(&mut h, &[typed.clone(), mdi("G49"), mdi("G10 L2 P1 Z-118")]);
    at_rest(&mut h, "zero point");
    blocked(
        &mut h,
        "fine.ngc",
        "Check the zero point: line 7 goes 4 mm past the lower Z",
        Some(7),
    );
    let tool = ToolValues {
        number: 1,
        x_offset: 51.0,
        z_offset: 0.0,
        x_wear: 0.0,
        z_wear: 0.0,
        nose_radius: 0.4,
        orientation: 2,
    };
    send(
        &mut h,
        &[typed, mdi("G10 L2 P1 Z0"), Command::SetTool(tool)],
    );
    // the page reads the tool table once a second
    sleep(Duration::from_millis(1200));
    at_rest(&mut h, "tool offset");
    blocked(
        &mut h,
        "fine.ngc",
        "Check the zero point: line 5 goes 1 mm past the upper X",
        Some(5),
    );
}
