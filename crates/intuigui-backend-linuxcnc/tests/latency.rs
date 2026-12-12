//! Status age at the screen (roadmap phase 1.6), measured on the ModuLathe v2 sim.
//!
//! Reference: HAL's servo thread. During a constant-velocity move the joint feedback pin
//! `joint.1.pos-fb` (Z, `motion(9)`) is the position at the latest servo period (1 ms on
//! the sim, `[EMCMOT]SERVO_PERIOD`). Read right after a status snapshot is returned, the
//! distance between it and the snapshot's Z, divided by the feed, is how old the
//! snapshot's position is when the screen gets it. The feed comes from the program
//! (`F1200` = 20 mm/s), not from the backend.
//!
//! Target from the roadmap: 20–50 ms for DRO and twin; the test fails above 50 ms (p95).
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them.

mod common;

use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{env_dirs, start_sim};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_controller::Controller;
use intuigui_protocol::{Axis, Command, IoValue, MachineState, OperatingMode, ProgramState};

const FEED_MM_S: f64 = 20.0;

fn wait(c: &mut LinuxCnc, what: &str, pred: impl Fn(&intuigui_protocol::MachineStatus) -> bool) {
    let t0 = Instant::now();
    while !pred(&c.status().unwrap_or_else(|e| panic!("{e}"))) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out: {what}");
        sleep(Duration::from_millis(20));
    }
}

fn pct(v: &[f64], p: f64) -> f64 {
    let i = ((v.len() as f64 - 1.0) * p).round() as usize;
    v[i]
}

#[test]
fn status_age_at_the_screen() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let work = std::env::temp_dir().join("intuigui-latency");
    let _sim = start_sim(&lcnc, &sim, &work);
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
    wait(&mut c, "on", |s| s.state == MachineState::On);
    c.command(&Command::HomeAll)
        .unwrap_or_else(|e| panic!("{e}"));
    wait(&mut c, "homed", |s| s.homed.iter().all(|(_, h)| *h));
    c.command(&Command::SetMode(OperatingMode::ManualDataInput))
        .unwrap_or_else(|e| panic!("{e}"));
    // 100 mm at 20 mm/s: 5 s of constant velocity after a short ramp.
    c.command(&Command::ManualDataInput("G94 G1 Z-100 F1200".into()))
        .unwrap_or_else(|e| panic!("{e}"));

    let mut ages_ms = Vec::new();
    let mut calls_ms = Vec::new();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(4) {
        let start = Instant::now();
        let s = c.status().unwrap_or_else(|e| panic!("{e}"));
        calls_ms.push(start.elapsed().as_secs_f64() * 1e3);
        let hal = c
            .read_io(&["joint.1.pos-fb"])
            .unwrap_or_else(|e| panic!("{e}"));
        let z_hal = match hal.first() {
            Some(IoValue::Float(f)) => *f,
            Some(IoValue::Signed(i)) => *i as f64,
            other => panic!("joint.1.pos-fb: {other:?}"),
        };
        let z = s
            .machine_position
            .iter()
            .find(|(a, _)| *a == Axis::Z)
            .map(|(_, z)| *z)
            .unwrap_or(f64::NAN);
        let moving = s.velocity.is_some_and(|v| (v - FEED_MM_S).abs() < 1e-3);
        // Only samples well inside the move, at the programmed feed.
        if moving && z < -5.0 && z > -95.0 {
            // Z decreases, so an older snapshot shows a larger Z than HAL now.
            ages_ms.push((z - z_hal) / FEED_MM_S * 1e3);
        }
        sleep(Duration::from_millis(10));
    }
    c.command(&Command::Abort).unwrap_or_else(|e| panic!("{e}"));
    wait(&mut c, "idle", |s| s.program_state == ProgramState::Idle);
    let _ = c.shutdown();

    assert!(ages_ms.len() > 50, "too few samples: {}", ages_ms.len());
    ages_ms.sort_by(f64::total_cmp);
    calls_ms.sort_by(f64::total_cmp);
    let (p50, p95, max) = (pct(&ages_ms, 0.5), pct(&ages_ms, 0.95), pct(&ages_ms, 1.0));
    eprintln!(
        "status age at the screen over {} samples: p50 {p50:.2} ms, p95 {p95:.2} ms, max {max:.2} ms; \
         one status() call p50 {:.2} ms, p95 {:.2} ms",
        ages_ms.len(),
        pct(&calls_ms, 0.5),
        pct(&calls_ms, 0.95)
    );
    assert!(
        p50 >= -1.0,
        "snapshot newer than HAL by {p50} ms: measurement wrong"
    );
    assert!(
        p95 <= 50.0,
        "p95 status age {p95:.2} ms is over the 50 ms target"
    );
}
