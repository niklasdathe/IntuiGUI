//! The load on the spindle motor and the machine's name (issue #83), on the Intui lathe of
//! `linuxcnc-lathe-sim`, which estimates the load from the cut (its README, "Spindle load").
//!
//! Reference: Kienzle's law `Fc = kc1.1 · ap · f^(1 − mc)` (O. Kienzle, VDI-Z 94, 1952) with
//! the torque `Fc · r` at the middle of the cut, worked out here by hand for one pass, against
//! the motor's rated torque. Steel, motor and machine name are those the sim's
//! `configs/intui_lathe/machine.inc` states. This is a simulated load, not a measured one.
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them.

mod common;

use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{env_dirs, stage_machine, start_staged};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_controller::Controller;
use intuigui_protocol::{Axis, Command, MachineStatus, OperatingMode, ProgramState};

fn status(c: &mut LinuxCnc) -> MachineStatus {
    c.status().unwrap_or_else(|e| panic!("{e}"))
}

fn load(s: &MachineStatus) -> f64 {
    s.spindles[0]
        .load_percent
        .unwrap_or_else(|| panic!("no load"))
}

/// Sends a block and calls `each` with the status until it is done.
fn block(c: &mut LinuxCnc, text: &str, mut each: impl FnMut(&MachineStatus)) {
    c.command(&Command::ManualDataInput(text.into()))
        .unwrap_or_else(|e| panic!("{text}: {e}"));
    sleep(Duration::from_millis(100));
    let t0 = Instant::now();
    loop {
        let s = status(c);
        each(&s);
        if s.program_state == ProgramState::Idle {
            return;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(40),
            "{text} does not end"
        );
        sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_cut_shows_the_load_kienzles_law_gives() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let work = std::env::temp_dir().join("intuigui-spindle-load");
    stage_machine(&sim, &work, "linuxcncrsh", "intui_lathe");
    // a bar of 40 mm in the chuck
    let ini = work.join("m.ini");
    let text = std::fs::read_to_string(&ini).unwrap_or_default();
    let (before, stock) = text
        .split_once("[STOCK]")
        .unwrap_or_else(|| panic!("no [STOCK]"));
    let bar = stock.replacen("DIAMETER = 0", "DIAMETER = 40", 1);
    assert_ne!(bar, stock);
    std::fs::write(&ini, format!("{before}[STOCK]{bar}")).unwrap_or_else(|e| panic!("{e}"));

    let _sim = start_staged(&lcnc, &work, &lcnc.join("bin"));
    let mut c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    assert_eq!(
        c.capabilities().machine.as_deref(),
        Some("Intui lathe (1.5 kW servo spindle)")
    );
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
        sleep(Duration::from_millis(200));
    }
    let t0 = Instant::now();
    while !status(&mut c).homed.iter().all(|(_, h)| *h) {
        assert!(t0.elapsed() < Duration::from_secs(60), "not homed");
        sleep(Duration::from_millis(100));
    }
    c.command(&Command::SetMode(OperatingMode::ManualDataInput))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(load(&status(&mut c)), 0.0);

    // 0.5 mm deep at 0.25 mm per turn and 1000 rpm
    let (depth, feed, bar_radius) = (0.5, 0.25_f64, 20.0);
    for text in [
        "G21 G18 G8",
        "G53 G0 X60",
        "T1 M6 G43",
        "G97 S1000 M3",
        "G95 F0.25",
        "G0 X19.5 Z2",
    ] {
        block(&mut c, text, |_| {});
    }
    let mut loads = Vec::new();
    block(&mut c, "G1 Z-20", |s| {
        let z = s.work_position.iter().find(|(a, _)| *a == Axis::Z);
        if z.is_some_and(|(_, z)| (-18.0..-4.0).contains(z)) {
            loads.push(load(s));
        }
    });
    block(&mut c, "M5", |_| {});
    loads.sort_by(f64::total_cmp);
    assert!(loads.len() > 20, "{} readings", loads.len());
    let middle = loads[loads.len() / 2];

    let (kc11, mc, rated_nm) = (1500.0, 0.22, 6.13);
    let force = kc11 * depth * feed.powf(1.0 - mc);
    let torque = force * (bar_radius - depth / 2.0) / 1000.0;
    let want = 100.0 * torque / rated_nm;
    eprintln!("load {middle:.1} %, Kienzle {want:.1} %");
    assert!(
        (middle - want).abs() < 0.03 * want,
        "{middle} % for {want} %"
    );
}
