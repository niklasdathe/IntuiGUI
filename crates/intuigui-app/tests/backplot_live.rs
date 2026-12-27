//! The tool trace the program page records on LinuxCNC stays on LinuxCNC's own
//! canonical path (roadmap phase 2.3).
//!
//! Reference: `linuxcnc-lathe-sim`'s `runner/trace_check.py` (closed-loop phase C0):
//! LinuxCNC's standalone interpreter `rs274` gives the canonical path of the same
//! program, ini and tool table, and `compare` measures each sample's distance to it.
//! The program sets `G64 P0.0001`, as IntuiCAM's programs do: with `P0.001` LinuxCNC cut up
//! to 20 µm into corners where an arc meets a line almost tangentially (IntuiCAM issue 467).
//! The sim's own C0 gate allows P + 1 µm, and so does this test. The page samples the
//! status every 10 ms instead of every servo period, so only the distance of each
//! sample is held, not the corner misses, which need the servo-rate trace.
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them. Also needs a
//! wgpu driver (Mesa), like the other screen tests.

#[path = "../../intuigui-backend-linuxcnc/tests/common/mod.rs"]
mod common;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command as Proc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{env_dirs, start_sim};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_protocol::{Command, ProgramState};

/// The answer to the bar and the zero, asked before a program runs (issue #221).
const HELD: &str = "It is held like this and the zero is set";

type H = Harness<'static, IntuiGui>;

/// Path tolerance the program sets (G64 P, mm) and the allowance on top (sim C0 gate).
const P_TOL: f64 = 0.0001;
const ALLOW: f64 = 0.001;

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

/// `turn.ngc` with `G64 P0.0001` before its first motion block, as the sim's C0 tests
/// stage their programs (`tests/test_trace.py with_path_tolerance`).
fn staged_program(dir: &Path) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../intuigui-controller/tests/reference/conformance/turn.ngc");
    let text = std::fs::read_to_string(src).unwrap_or_else(|e| panic!("{e}"));
    let mut out = String::new();
    let mut done = false;
    for l in text.lines() {
        let t = l.trim();
        if !done && !t.is_empty() && !t.starts_with(['%', '(', ';']) {
            out.push_str("G64 P0.0001\n");
            done = true;
        }
        out.push_str(l);
        out.push('\n');
    }
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{e}"));
    let p = dir.join("turn_g64.ngc");
    std::fs::write(&p, out).unwrap_or_else(|e| panic!("{e}"));
    p
}

#[test]
fn page_trace_stays_on_the_rs274_path() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let work = std::env::temp_dir().join("intuigui-backplot-live");
    let _ = std::fs::remove_dir_all(&work);
    let programs = work.join("programs");
    let ngc = staged_program(&programs);

    let _sim = start_sim(&lcnc, &sim, &work.join("sim"));
    let c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let mut gui = IntuiGui::new(Box::new(c));
    gui.machine.set_program_dir(programs.clone());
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
    loop {
        h.state_mut().machine.poll();
        let homed = h
            .state()
            .machine
            .status()
            .is_some_and(|s| s.homed.iter().all(|(_, x)| *x));
        if homed {
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "homing timed out");
        sleep(Duration::from_millis(100));
    }
    sleep(Duration::from_millis(500));

    press(&mut h, "Program");
    press(&mut h, "turn_g64.ngc");
    press(&mut h, HELD);
    press(&mut h, "Run program");
    let t0 = Instant::now();
    let mut started = false;
    let mut shot = false;
    loop {
        h.state_mut().machine.poll();
        let st = h
            .state()
            .machine
            .status()
            .map(|s| s.program_state)
            .unwrap_or(ProgramState::Idle);
        started |= st != ProgramState::Idle;
        // A picture mid-run: the second turning pass (line 11 of the staged program).
        let line = h.state().machine.status().map_or(0, |s| s.program_line);
        if !shot && line >= 11 && std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
            shot = true;
            h.step();
            h.step();
            let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
            img.save(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../docs/images/program-toolpath.png"),
            )
            .unwrap_or_else(|e| panic!("save: {e}"));
        }
        if started && st == ProgramState::Idle {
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
    let trace = h
        .state()
        .machine
        .program_page()
        .backplot()
        .map(|b| b.trace().to_vec())
        .unwrap_or_default();
    assert!(trace.len() > 50, "only {} samples", trace.len());
    let mut csv = String::from(
        "sample,t_s,x_mm,z_mm,spindle_revs,spindle_deg,spindle_rpm,vel_mm_s,tool,line,motion_type,in_position\n",
    );
    for (i, p) in trace.iter().enumerate() {
        let _ = writeln!(
            csv,
            "{i},0,{},{},0,0,0,0,1,{},0,0",
            p.machine.1, p.machine.0, p.line
        );
    }
    let csv_path = work.join("page_trace.csv");
    std::fs::write(&csv_path, csv).unwrap_or_else(|e| panic!("{e}"));
    let out = Proc::new("python3")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle/page_trace_check.py"))
        .arg(&lcnc)
        .arg(&sim)
        .arg(&ngc)
        .arg(&csv_path)
        .output()
        .unwrap_or_else(|e| panic!("trace_check: {e}"));
    let r: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "trace_check output: {e}\n{}",
            String::from_utf8_lossy(&out.stderr)
        )
    });
    eprintln!(
        "{} samples, max deviation {} mm, worst {}",
        r["samples"], r["max_deviation_mm"], r["worst_sample"]
    );
    assert_eq!(r["ended_on_last_segment"], true, "{r}");
    let dev = r["max_deviation_mm"].as_f64().unwrap_or(f64::MAX);
    assert!(dev <= P_TOL + ALLOW, "max deviation {dev} mm: {r}");
}
