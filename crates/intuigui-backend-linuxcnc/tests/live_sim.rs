//! The LinuxCNC backend against LinuxCNC itself, on the ModuLathe v2 of
//! `linuxcnc-lathe-sim` (roadmap phase 1.3–1.4).
//!
//! Reference: LinuxCNC's own Python interface (`linuxcnc.stat`, documented in the LinuxCNC
//! manual, "Python Interface"), read by `tests/oracle/stat.py` at the same moment as the
//! backend's snapshot, after each step of a scripted session. Expected values come from
//! that oracle, not from the backend.
//!
//! Needs `LINUXCNC_DIR` (a built LinuxCNC 2.10 `uspace` tree, run in place) and
//! `LINUXCNC_LATHE_SIM_DIR` (a checkout of linuxcnc-lathe-sim); skips without them.

use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Proc, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_controller::Controller;
use intuigui_protocol::{Axis, Command, MachineStatus, OperatingMode, ProgramState};

struct Sim {
    child: Child,
    lcnc: PathBuf,
}

impl Drop for Sim {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // `linuxcnc` leaves realtime and HAL behind when killed; its own script cleans up.
        let _ = Proc::new(self.lcnc.join("scripts/realtime"))
            .arg("stop")
            .env("LD_LIBRARY_PATH", self.lcnc.join("lib"))
            .output();
    }
}

fn env_dirs() -> Option<(PathBuf, PathBuf)> {
    let lcnc = std::env::var_os("LINUXCNC_DIR")?;
    let sim = std::env::var_os("LINUXCNC_LATHE_SIM_DIR")?;
    Some((lcnc.into(), sim.into()))
}

fn python_env(cmd: &mut Proc, lcnc: &Path) {
    cmd.env("LD_LIBRARY_PATH", lcnc.join("lib"))
        .env("PYTHONPATH", lcnc.join("lib/python"));
}

/// Stage the sim's headless ModuLathe ini with `DISPLAY = linuxcncrsh`, using the sim's
/// own staging helper, and start LinuxCNC.
fn start_sim(lcnc: &Path, sim: &Path, work: &Path) -> Sim {
    std::fs::create_dir_all(work).unwrap_or(());
    let tool = work.join("tool.tbl");
    std::fs::copy(sim.join("configs/modulathe_v2/tool.tbl"), &tool).unwrap_or(0);
    std::fs::write(work.join("m.var"), "").unwrap_or(());
    let script = format!(
        "import sys; sys.path.insert(0, {runner:?}); import run_headless as rh; \
         rh.stage_headless_ini({src:?}, {dst:?}, display_cmd='linuxcncrsh', \
         param_file={var:?}, tool_table={tool:?})",
        runner = sim.join("runner").display().to_string(),
        src = sim
            .join("configs/modulathe_v2/modulathe_v2_headless.ini")
            .display()
            .to_string(),
        dst = work.join("m.ini").display().to_string(),
        var = work.join("m.var").display().to_string(),
        tool = tool.display().to_string(),
    );
    let staged = Proc::new("python3").args(["-c", &script]).status();
    assert!(
        staged.is_ok_and(|s| s.success()),
        "staging the sim ini failed"
    );

    let mut cmd = Proc::new(lcnc.join("scripts/linuxcnc"));
    cmd.arg(work.join("m.ini"))
        .current_dir(work)
        .env_remove("DISPLAY")
        .env(
            "PATH",
            format!(
                "{}:{}:{}",
                lcnc.join("bin").display(),
                lcnc.join("scripts").display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        )
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    python_env(&mut cmd, lcnc);
    if std::env::var_os("RTAPI_UID").is_none() {
        cmd.env("RTAPI_UID", "65534");
    }
    let child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("cannot start linuxcnc: {e}"));
    let sim = Sim {
        child,
        lcnc: lcnc.to_path_buf(),
    };
    let t0 = Instant::now();
    while TcpStream::connect("127.0.0.1:5007").is_err() {
        assert!(
            t0.elapsed() < Duration::from_secs(60),
            "linuxcncrsh did not come up"
        );
        sleep(Duration::from_millis(200));
    }
    sim
}

/// One snapshot from the oracle.
fn oracle(lcnc: &Path) -> serde_json::Value {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle/stat.py");
    let mut cmd = Proc::new("python3");
    cmd.arg(script).arg("XZ");
    python_env(&mut cmd, lcnc);
    let out = cmd.output().unwrap_or_else(|e| panic!("oracle: {e}"));
    assert!(
        out.status.success(),
        "oracle failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null)
}

fn axis_list(v: &[(Axis, f64)]) -> Vec<f64> {
    v.iter().map(|(_, x)| *x).collect()
}

fn close(a: &[f64], b: &serde_json::Value, what: &str) {
    let b: Vec<f64> = b
        .as_array()
        .map(|v| v.iter().filter_map(|x| x.as_f64()).collect())
        .unwrap_or_default();
    assert_eq!(a.len(), b.len(), "{what}: {a:?} vs {b:?}");
    for (x, y) in a.iter().zip(&b) {
        assert!(
            (x - y).abs() < 1e-6,
            "{what}: backend {a:?}, linuxcnc.stat {b:?}"
        );
    }
}

/// Compare a backend snapshot with the oracle, field by field.
fn compare(step: &str, s: &MachineStatus, o: &serde_json::Value) {
    let name = |v: &dyn core::fmt::Debug| format!("{v:?}");
    assert_eq!(
        name(&s.state),
        o["state"].as_str().unwrap_or(""),
        "{step}: state"
    );
    assert_eq!(
        name(&s.mode),
        o["mode"].as_str().unwrap_or(""),
        "{step}: mode"
    );
    assert_eq!(
        name(&s.program_state),
        o["program_state"].as_str().unwrap_or(""),
        "{step}: program state"
    );
    let homed: Vec<bool> = s.homed.iter().map(|(_, h)| *h).collect();
    let o_homed: Vec<bool> = o["homed"]
        .as_array()
        .map(|v| v.iter().filter_map(|x| x.as_bool()).collect())
        .unwrap_or_default();
    assert_eq!(homed, o_homed, "{step}: homed");
    close(
        &axis_list(&s.machine_position),
        &o["machine_position"],
        step,
    );
    close(&axis_list(&s.work_position), &o["work_position"], step);
    close(&axis_list(&s.work_offset), &o["work_offset"], step);
    assert!(
        (s.feed_override_percent - o["feed_override_percent"].as_f64().unwrap_or(-1.0)).abs()
            < 1e-6,
        "{step}: feed override"
    );
    assert_eq!(
        name(&s.spindles[0].direction),
        o["spindle_direction"].as_str().unwrap_or(""),
        "{step}: spindle direction"
    );
    assert_eq!(
        s.flood,
        o["flood"].as_bool().unwrap_or(!s.flood),
        "{step}: flood"
    );
    assert_eq!(
        s.tool.unwrap_or(0) as i64,
        o["tool"].as_i64().unwrap_or(-1),
        "{step}: tool"
    );
    assert_eq!(
        s.program.as_deref(),
        o["program"].as_str(),
        "{step}: program file"
    );
}

fn wait_for(c: &mut LinuxCnc, what: &str, pred: impl Fn(&MachineStatus) -> bool) -> MachineStatus {
    let t0 = Instant::now();
    loop {
        let s = c.status().unwrap_or_else(|e| panic!("status: {e}"));
        if pred(&s) {
            return s;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(60),
            "timed out waiting for {what}: {s:?}"
        );
        sleep(Duration::from_millis(50));
    }
}

fn step(c: &mut LinuxCnc, cmd: Command) {
    c.command(&cmd)
        .unwrap_or_else(|e| panic!("{cmd:?} refused: {e}"));
}

#[test]
fn backend_matches_linuxcnc_stat_over_a_session() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let work = std::env::temp_dir().join("intuigui-live-sim");
    let _sim = start_sim(&lcnc, &sim, &work);
    let mut c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    assert_eq!(c.capabilities().axes, vec![Axis::X, Axis::Z]);

    let s = c.status().unwrap_or_else(|e| panic!("{e}"));
    compare("start", &s, &oracle(&lcnc));

    step(&mut c, Command::ResetEmergencyStop);
    step(&mut c, Command::PowerOn);
    let s = wait_for(&mut c, "power on", |s| {
        s.state == intuigui_protocol::MachineState::On
    });
    compare("power on", &s, &oracle(&lcnc));

    step(&mut c, Command::SetMode(OperatingMode::Manual));
    step(&mut c, Command::HomeAll);
    let s = wait_for(&mut c, "homed", |s| s.homed.iter().all(|(_, h)| *h));
    compare("homed", &s, &oracle(&lcnc));

    step(&mut c, Command::SetMode(OperatingMode::ManualDataInput));
    step(&mut c, Command::ManualDataInput("G0 X10 Z-5".into()));
    let s = wait_for(&mut c, "MDI move", |s| {
        s.program_state == ProgramState::Idle
            && s.machine_position
                .iter()
                .any(|(a, x)| *a == Axis::Z && (x + 5.0).abs() < 1e-3)
    });
    compare("after MDI", &s, &oracle(&lcnc));

    // A refused move comes back as an error event, not silence.
    let _ = c.command(&Command::ManualDataInput("G0 X9999".into()));
    sleep(Duration::from_millis(300));
    let events = c.events().unwrap_or_else(|e| panic!("{e}"));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, intuigui_protocol::Event::Error(m) if m.contains("limit"))),
        "soft-limit error expected, got {events:?}"
    );

    step(&mut c, Command::SetMode(OperatingMode::Automatic));
    let program = sim.join("nc_files/01_facing_and_od_turn.ngc");
    step(&mut c, Command::OpenProgram(program.display().to_string()));
    step(&mut c, Command::Run { from_line: None });
    wait_for(&mut c, "running", |s| {
        s.program_state == ProgramState::Running
    });
    step(&mut c, Command::Pause);
    let s = wait_for(&mut c, "paused", |s| {
        s.program_state == ProgramState::Paused
    });
    compare("paused", &s, &oracle(&lcnc));
    step(&mut c, Command::Abort);
    let s = wait_for(&mut c, "aborted", |s| s.program_state == ProgramState::Idle);
    compare("aborted", &s, &oracle(&lcnc));

    let _ = c.shutdown();
}
