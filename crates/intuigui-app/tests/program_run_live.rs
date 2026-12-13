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
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them. Also needs a
//! wgpu driver (Mesa), like the other screen tests.

#[path = "../../intuigui-backend-linuxcnc/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::process::Command as Proc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{env_dirs, start_sim};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::log::Kind;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_protocol::{Axis, Command, MachineStatus, ProgramState};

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
}

fn axis(s: &MachineStatus, a: Axis) -> f64 {
    s.machine_position
        .iter()
        .find(|(x, _)| *x == a)
        .map(|(_, v)| *v)
        .unwrap_or(f64::NAN)
}

#[test]
fn page_run_covers_what_the_runner_covers() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let out = Proc::new("python3")
        .arg(sim.join("runner/run_sim.py"))
        .arg("--linuxcnc-dir")
        .arg(&lcnc)
        .arg("--ini")
        .arg(sim.join("configs/modulathe_v2/modulathe_v2_headless.ini"))
        .arg("--ngc")
        .arg(programs().join("turn.ngc"))
        .args(["--timeout", "120"])
        .output()
        .unwrap_or_else(|e| panic!("run_sim.py: {e}"));
    let r: serde_json::Value =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("run_sim.py output: {e}"));
    assert_eq!(r["ok"], true, "runner: {r}");
    let want = |k: &str| {
        r[k].as_f64()
            .unwrap_or_else(|| panic!("runner gives no {k}"))
    };

    let _sim = start_sim(&lcnc, &sim, &std::env::temp_dir().join("intuigui-run"));
    let c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let mut gui = IntuiGui::new(Box::new(c));
    gui.machine.set_program_dir(programs());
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

    press(&mut h, "Program");
    press(&mut h, "turn.ngc");
    press(&mut h, "Run program");
    let (mut x0, mut x1, mut z0, mut z1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    let t0 = Instant::now();
    let mut started = false;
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
        assert!(
            t0.elapsed() < Duration::from_secs(120),
            "program did not end"
        );
        sleep(Duration::from_millis(10));
    }
    h.step();
    h.step();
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
