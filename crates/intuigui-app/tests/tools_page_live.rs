//! The tools page on LinuxCNC (issue #96): a touch-off as an operator does it, and after
//! each press LinuxCNC's own status and tool table hold what the page set.
//!
//! Reference: `linuxcnc.stat` (LinuxCNC manual, "Python Interface"), read by the LinuxCNC
//! backend's `tests/oracle/stat.py` and `tool_table.py`, on the ModuLathe v2 of
//! `linuxcnc-lathe-sim`; the values themselves in closed form (tool offset = machine
//! position − zero point − what the position shall read).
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
use intuigui_protocol::MachineStatus;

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
            t0.elapsed() < Duration::from_secs(30),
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

#[test]
fn touching_off_on_the_page_sets_what_linuxcnc_uses() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let work = std::env::temp_dir().join("intuigui-tools-page");
    let _sim = start_sim(&lcnc, &sim, &work);
    let c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let mut h: H = Harness::builder()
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
    settle(&mut h, "reset", |_| true);
    press(&mut h, "Switch on");
    settle(&mut h, "on", |s| {
        s.state == intuigui_protocol::MachineState::On
    });
    press(&mut h, "Home all axes");
    settle(&mut h, "homed", |s| s.homed.iter().all(|(_, x)| *x));
    h.get_by_label("Command").focus();
    h.get_by_label("Command").type_text("G0 X37 Z32");
    h.step();
    press(&mut h, "Run command");
    settle(&mut h, "move", |s| near(s.machine_position[1].1, 32.0));
    // the last millimetre by jogging, as an operator touches the part
    press(&mut h, "Z-");
    let s = settle(&mut h, "jog", |s| {
        (s.machine_position[1].1 - 31.0).abs() < 1e-3
    });
    let (x, z) = (s.machine_position[0].1, s.machine_position[1].1);

    let check = |h: &mut H, step: &str| {
        sleep(Duration::from_millis(300));
        compare(step, &status(h), &oracle(&lcnc, "stat.py"));
    };
    press(&mut h, "Tools");
    press(&mut h, "T1 is in the toolpost");
    settle(&mut h, "T1", |s| s.tool == Some(1));
    check(&mut h, "tool in place");

    press(&mut h, "Set the zero point here");
    let s = settle(&mut h, "zero", |s| near(s.work_position[1].1, 0.0));
    assert!((s.work_offset[1].1 - z).abs() < 1e-3, "{s:?}");
    check(&mut h, "zero point");

    enter(&mut h, "Measured Ø", "24.8");
    press(&mut h, "Set X");
    settle(&mut h, "X", |s| near(s.work_position[0].1, 12.4));
    check(&mut h, "tool X");
    let table = oracle(&lcnc, "tool_table.py");
    let entry = |n: u64| {
        let tools = table.as_array().cloned().unwrap_or_default();
        tools
            .into_iter()
            .find(|t| t["number"] == n)
            .unwrap_or_default()
    };
    let got = entry(1)["x_offset"].as_f64().unwrap_or(f64::NAN);
    assert!((got - (x - 12.4)).abs() < 1e-3, "{got}");
    assert!(near(entry(2)["x_offset"].as_f64().unwrap_or(f64::NAN), 0.0));

    // the page reads the table back and says that the offsets are in use
    sleep(Duration::from_millis(300));
    h.step();
    h.get_by_label("In the toolpost, its offsets are in use");

    // a part 0.08 mm too thick: LinuxCNC's offset takes the wear, 0.04 mm (issue #137)
    enter(&mut h, "Wanted Ø", "20");
    enter(&mut h, "Part's Ø", "20.08");
    press(&mut h, "Correct the tool");
    settle(&mut h, "wear", |s| near(s.work_position[0].1, 12.44));
    check(&mut h, "wear");
    let worn = oracle(&lcnc, "tool_table.py")[0]["x_offset"].as_f64();
    assert!(near(worn.unwrap_or(f64::NAN), got - 0.04), "{worn:?}");
    h.step();
    assert!(h.query_all_by_label_contains("X wear: -0.040 now").count() > 0);
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        h.step();
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
        img.save(dir.join("tools-page-linuxcnc.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }
    assert!(
        h.state().machine.log().entries().is_empty(),
        "{:?}",
        h.state().machine.log().entries()
    );
}
