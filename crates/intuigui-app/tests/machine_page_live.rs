//! The machine page on LinuxCNC (roadmap phase 3.2): the operator's presses on the page,
//! and after each one IntuiGUI's state equals LinuxCNC's own.
//!
//! Reference: `linuxcnc.stat` (LinuxCNC manual, "Python Interface"), read by the LinuxCNC
//! backend's `tests/oracle/stat.py`, on the ModuLathe v2 of `linuxcnc-lathe-sim`.
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them. Also needs a
//! wgpu driver (Mesa), like the other screen tests.

#[path = "../../intuigui-backend-linuxcnc/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::process::Command as Proc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{compare, env_dirs, python_env, start_sim};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_protocol::{MachineStatus, SpindleDirection};

fn oracle(lcnc: &Path) -> serde_json::Value {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../intuigui-backend-linuxcnc/tests/oracle/stat.py");
    let mut cmd = Proc::new("python3");
    cmd.arg(script).arg("XZ");
    python_env(&mut cmd, lcnc);
    let out = cmd.output().unwrap_or_else(|e| panic!("oracle: {e}"));
    serde_json::from_slice(&out.stdout).unwrap_or_default()
}

type H = Harness<'static, IntuiGui>;

fn status(h: &mut H) -> MachineStatus {
    h.state_mut()
        .machine
        .controller_mut()
        .status()
        .unwrap_or_else(|e| panic!("{e}"))
}

/// Step the page until the machine stands still (or `pred` holds), then read status.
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
            return s;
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

#[test]
fn page_actions_match_linuxcnc() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let _sim = start_sim(&lcnc, &sim, &std::env::temp_dir().join("intuigui-page"));
    let c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(
            |ui, app: &mut IntuiGui| app.ui(ui),
            IntuiGui::new(Box::new(c)).for_experts(),
        );
    h.step();

    press(&mut h, "Reset emergency stop");
    let s = settle(&mut h, "reset", |_| true);
    compare("reset", &s, &oracle(&lcnc));
    press(&mut h, "Switch on");
    let s = settle(&mut h, "on", |_| true);
    compare("switch on", &s, &oracle(&lcnc));
    press(&mut h, "Home all axes");
    let s = settle(&mut h, "homed", |s| s.homed.iter().all(|(_, x)| *x));
    compare("homed", &s, &oracle(&lcnc));
    h.get_by_label("Ready");

    press(&mut h, "Z-");
    let s = settle(&mut h, "jog", |_| true);
    compare("jog Z- 1 mm", &s, &oracle(&lcnc));
    assert!((s.machine_position[1].1 + 1.0).abs() < 1e-4, "{s:?}");

    h.get_by_label("Command").focus();
    h.get_by_label("Command").type_text("G0 X10 Z-5");
    h.step();
    press(&mut h, "Run command");
    let s = settle(&mut h, "command", |s| {
        (s.machine_position[1].1 + 5.0).abs() < 1e-3
    });
    compare("typed command", &s, &oracle(&lcnc));

    press(&mut h, "Forward");
    let s = settle(&mut h, "spindle", |s| {
        s.spindles[0].direction == SpindleDirection::Clockwise
    });
    compare("spindle forward", &s, &oracle(&lcnc));
    press(&mut h, "Coolant on");
    let s = settle(&mut h, "coolant", |s| s.flood);
    compare("coolant on", &s, &oracle(&lcnc));
    press(&mut h, "Stop");
    press(&mut h, "Coolant off");
    let s = settle(&mut h, "off", |s| !s.flood);
    compare("spindle and coolant off", &s, &oracle(&lcnc));
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        h.step();
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
        img.save(dir.join("machine-page-linuxcnc.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
        h.get_by_label("Speed").focus();
        h.step();
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.get_by_label("Speed").type_text("9000");
        h.run_steps(3);
        h.render()
            .unwrap_or_else(|e| panic!("render: {e}"))
            .save(dir.join("spindle-top-speed.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }
}
