//! Setting two tools with test cuts from the tools page on LinuxCNC (issue #116).
//!
//! Reference: LinuxCNC. It opens and runs the programs the page writes, changes the tools
//! and moves the slides of the ModuLathe v2 of `linuxcnc-lathe-sim`; its own tool table
//! (`linuxcnc.stat.tool_table`, LinuxCNC manual, "Python Interface") then holds the new
//! offsets. The readings are the commanded sizes of those programs plus a chosen error
//! (closed form: the offset has to move by minus that error).
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them.

#[path = "../../intuigui-backend-linuxcnc/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::process::Command as Proc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{env_dirs, python_env, start_sim};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_protocol::{MachineState, MachineStatus, ProgramState};

type H = Harness<'static, IntuiGui>;

fn oracle(lcnc: &Path, script: &str) -> serde_json::Value {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../intuigui-backend-linuxcnc/tests/oracle")
        .join(script);
    let mut cmd = Proc::new("python3");
    cmd.arg(script);
    python_env(&mut cmd, lcnc);
    let out = cmd.output().unwrap_or_else(|e| panic!("oracle: {e}"));
    serde_json::from_slice(&out.stdout).unwrap_or_default()
}

fn status(h: &mut H) -> MachineStatus {
    let c = h.state_mut().machine.controller_mut();
    c.status().unwrap_or_else(|e| panic!("{e}"))
}

/// Step the page until `pred` holds and the machine stands still.
fn settle(h: &mut H, what: &str, pred: impl Fn(&MachineStatus) -> bool) -> MachineStatus {
    let t0 = Instant::now();
    let mut last = status(h);
    loop {
        sleep(Duration::from_millis(100));
        h.step();
        let s = status(h);
        if pred(&s) && s == last {
            return s;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(240),
            "timed out: {what}: {s:?}"
        );
        last = s;
    }
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).scroll_to_me();
    for _ in 0..4 {
        h.step();
    }
    h.get_by_label(label).click();
    h.step();
    h.step();
}

fn enter(h: &mut H, label: &str, typed: &str) {
    h.get_by_label(label).scroll_to_me();
    for _ in 0..4 {
        h.step();
    }
    h.get_by_label(label).focus();
    h.step();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.step();
    h.get_by_label(label).type_text(typed);
    h.step();
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// Starts the round and waits until LinuxCNC has run it.
fn cut(h: &mut H) {
    press(h, "Start the cuts");
    settle(h, "the cuts", |s| s.program_state == ProgramState::Idle);
    h.get_by_label("Calculate the offsets");
}

/// The `G0` and `G1` words of a tool in a round's program: X as written, a diameter, and Z.
fn words(dir: &Path, round: usize, tool: u32, code: &str) -> (f64, f64) {
    let text = std::fs::read_to_string(dir.join(format!("set-tools-{round}.ngc")))
        .unwrap_or_else(|e| panic!("{e}"));
    let (mut now, mut x, mut z) = (0, f64::INFINITY, f64::INFINITY);
    for l in text.lines() {
        if let Some(n) = l.strip_prefix('T') {
            now = n
                .split(' ')
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
        }
        if now == tool && l.starts_with(code) {
            for w in l.split(' ').skip(1) {
                let v: f64 = w[1..].parse().unwrap_or(f64::NAN);
                if w.starts_with('X') {
                    x = x.min(v)
                } else {
                    z = z.min(v)
                }
            }
        }
    }
    (x, z)
}

#[test]
fn two_tools_are_set_on_linuxcnc() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let work = std::env::temp_dir().join("intuigui-set-tools");
    let _sim = start_sim(&lcnc, &sim, &work);
    let programs = std::env::temp_dir().join("intuigui-set-tools-programs");
    let _ = std::fs::remove_dir_all(&programs);
    std::fs::create_dir_all(&programs).unwrap_or_else(|e| panic!("{e}"));
    let c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let mut gui = IntuiGui::new(Box::new(c));
    gui.machine.set_expert(true);
    gui.machine.set_program_dir(programs.clone());
    let mut h: H = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    press(&mut h, "Reset emergency stop");
    settle(&mut h, "reset", |_| true);
    press(&mut h, "Switch on");
    settle(&mut h, "on", |s| s.state == MachineState::On);
    press(&mut h, "Home all axes");
    settle(&mut h, "homed", |s| s.homed.iter().all(|(_, x)| *x));
    enter(&mut h, "Command", "G0 X70 Z60");
    press(&mut h, "Run command");
    settle(&mut h, "move", |s| near(s.machine_position[1].1, 60.0));

    press(&mut h, "Tools");
    settle(&mut h, "table", |_| true);
    // Z zero at machine Z 20: the bar's front face
    press(&mut h, "T1 is in the toolpost");
    settle(&mut h, "T1", |s| s.tool == Some(1));
    enter(&mut h, "Z of the front face", "40");
    press(&mut h, "Set the zero point here");
    settle(&mut h, "zero", |s| near(s.work_offset[1].1, 20.0));
    press(&mut h, "Set all");
    let kinds = [
        "Turning tool",
        "Boring bar",
        "Threading tool",
        "Inside threading bar",
        "Drill bit",
    ];
    for n in (2..=16).filter(|n| *n != 7) {
        for kind in kinds {
            let other = format!("T{n}  {kind}");
            if h.query_by_label(&other).is_some() {
                press(&mut h, &other);
            }
        }
    }
    press(&mut h, "Plan the cuts");
    cut(&mut h);
    let (x, _) = words(&programs, 1, 1, "G0 X");
    enter(&mut h, "T1 turned Ø", &format!("{:.4}", x + 0.42));
    press(&mut h, "Calculate the offsets");
    press(&mut h, "Store this offset");
    settle(&mut h, "stored", |_| true);
    cut(&mut h);
    let (_, a) = words(&programs, 2, 1, "G1 ");
    let (x, z) = words(&programs, 2, 7, "G1 ");
    enter(&mut h, "T7 groove Ø", &format!("{:.4}", x - 0.6));
    enter(
        &mut h,
        "T7 A to its wall on the chuck side",
        &format!("{:.4}", z - 0.2 - a),
    );
    press(&mut h, "Calculate the offsets");
    press(&mut h, "Store this offset");
    settle(&mut h, "stored", |_| true);
    h.get_by_label("Set: T1, T7");
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        sleep(Duration::from_millis(300));
        h.step();
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
        img.save(dir.join("set-tools-linuxcnc.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }

    let table = oracle(&lcnc, "tool_table.py");
    let entry = |n: u64, what: &str| {
        let tools = table.as_array().cloned().unwrap_or_default();
        let t = tools.into_iter().find(|t| t["number"] == n);
        t.and_then(|t| t[what].as_f64()).unwrap_or(f64::NAN)
    };
    for (tool, what, want, tol) in [
        (1, "x_offset", -0.21, 1e-3),
        (1, "z_offset", 0.0, 1e-6),
        (7, "x_offset", 0.3, 1e-3),
        // the wall is read beside the corner's arc
        (7, "z_offset", 0.2, 0.01),
    ] {
        let got = entry(tool, what);
        assert!(
            (got - want).abs() < tol,
            "T{tool} {what}: {got}, not {want}"
        );
    }
    let log = h.state().machine.log().entries();
    assert!(log.is_empty(), "{log:?}");
}
