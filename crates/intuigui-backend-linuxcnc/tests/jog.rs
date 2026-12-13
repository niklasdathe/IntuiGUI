//! Jogging through the backend on the ModuLathe v2 sim (roadmap phase 3.2).
//!
//! Reference: LinuxCNC itself. `linuxcnc.stat` (via `tests/oracle/stat.py`) gives the
//! position after each jog. The speed unit of `set jog` / `set jog_incr`, which
//! `linuxcncrsh(1)` does not state, is units per minute (observed: speed 5 moved
//! 0.0833 mm/s, `motion.current-vel` 0.0833); the protocol's mm/s are checked here by
//! timing a continuous jog against the distance LinuxCNC reports.
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them.

mod common;

use std::path::Path;
use std::process::Command as Proc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{env_dirs, python_env, settled, start_sim};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_controller::Controller;
use intuigui_protocol::{Axis, Command, MachineState, MachineStatus, OperatingMode};

fn oracle_z(lcnc: &Path) -> f64 {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle/stat.py");
    let mut cmd = Proc::new("python3");
    cmd.arg(script).arg("XZ");
    python_env(&mut cmd, lcnc);
    let out = cmd.output().unwrap_or_else(|e| panic!("oracle: {e}"));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    v["machine_position"][1].as_f64().unwrap_or(f64::NAN)
}

fn wait_for(c: &mut LinuxCnc, what: &str, pred: impl Fn(&MachineStatus) -> bool) {
    let t0 = Instant::now();
    while !pred(&c.status().unwrap_or_else(|e| panic!("{e}"))) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out: {what}");
        sleep(Duration::from_millis(20));
    }
}

fn z(s: &MachineStatus) -> f64 {
    s.machine_position
        .iter()
        .find(|(a, _)| *a == Axis::Z)
        .map(|(_, z)| *z)
        .unwrap_or(f64::NAN)
}

#[test]
fn jog_moves_as_linuxcnc_reports() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let _sim = start_sim(&lcnc, &sim, &std::env::temp_dir().join("intuigui-jog"));
    let mut c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::SetMode(OperatingMode::Manual),
    ] {
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
    }
    wait_for(&mut c, "on", |s| s.state == MachineState::On);
    c.command(&Command::HomeAll)
        .unwrap_or_else(|e| panic!("{e}"));
    wait_for(&mut c, "homed", |s| s.homed.iter().all(|(_, h)| *h));

    // Increments: -1 mm, then -0.01 mm, each equal to LinuxCNC's own position change.
    for step in [-1.0, -0.01] {
        let before = oracle_z(&lcnc);
        c.command(&Command::JogIncrement {
            axis: Axis::Z,
            velocity: 5.0,
            distance: step,
        })
        .unwrap_or_else(|e| panic!("{e}"));
        let s = settled(&mut c);
        let after = oracle_z(&lcnc);
        assert!(
            (after - before - step).abs() < 1e-6,
            "jog {step}: linuxcnc.stat moved {}",
            after - before
        );
        assert!(
            (z(&s) - after).abs() < 1e-6,
            "backend {} vs stat {after}",
            z(&s)
        );
    }

    // Continuous: 10 (mm/s if the unit is per second) for about 1 s.
    let before = oracle_z(&lcnc);
    let t0 = Instant::now();
    c.command(&Command::JogContinuous {
        axis: Axis::Z,
        velocity: -10.0,
    })
    .unwrap_or_else(|e| panic!("{e}"));
    sleep(Duration::from_millis(1000));
    c.command(&Command::JogStop(Axis::Z))
        .unwrap_or_else(|e| panic!("{e}"));
    let held = t0.elapsed().as_secs_f64();
    settled(&mut c);
    let moved = before - oracle_z(&lcnc);
    eprintln!("continuous jog at 10 for {held:.3} s moved {moved:.3} mm");
    // The protocol's mm/s: ~10 mm (less the ramps); passed through unconverted to
    // linuxcncrsh, which takes units per minute (observed), it would be ~0.17 mm.
    assert!(
        moved > 0.8 * 10.0 * held && moved < 1.05 * 10.0 * held,
        "jog speed is not in mm/s: {moved} mm in {held} s"
    );
    let _ = c.shutdown();
}
