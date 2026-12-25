//! The spindle's top speed (issue #83), and that no typed block is lost right after a
//! refused move (issue #94).
//!
//! Reference: LinuxCNC on the ModuLathe v2 of `linuxcnc-lathe-sim`: the speed it turns the
//! spindle at when asked for more than `[SPINDLE_0] MAX_FORWARD_VELOCITY` and
//! `MAX_REVERSE_VELOCITY`, read from the HAL pin `spindle.0.speed-out` (`motion(9)`), and
//! `linuxcnc.stat`'s documented condition for typed blocks, an idle interpreter.
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them.

mod common;

use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{env_dirs, stage_sim, start_staged};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_controller::Controller;
use intuigui_protocol::{
    Axis, Command, CommandError, Event, IoValue, OperatingMode, ProgramState, TopSpeed,
};

fn mdi(c: &mut LinuxCnc, block: &str) -> Result<(), CommandError> {
    c.command(&Command::ManualDataInput(block.into()))
}

fn speed_out(c: &mut LinuxCnc) -> f64 {
    match c.read_io(&["spindle.0.speed-out"]).as_deref() {
        Ok([IoValue::Float(v)]) => *v,
        #[allow(clippy::cast_precision_loss)]
        Ok([IoValue::Signed(v)]) => *v as f64,
        other => panic!("speed-out: {other:?}"),
    }
}

#[test]
fn typed_blocks_and_top_speed() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let work = std::env::temp_dir().join("intuigui-top-speed");
    stage_sim(&sim, &work, "linuxcncrsh");
    // A reverse speed of its own, lower than forward.
    let ini = work.join("m.ini");
    let text = std::fs::read_to_string(&ini).unwrap_or_default();
    let forward = "MAX_FORWARD_VELOCITY = 2000.000";
    assert_eq!(text.matches(forward).count(), 1);
    let text = text.replace(forward, &format!("{forward}\nMAX_REVERSE_VELOCITY = -1500"));
    std::fs::write(&ini, text).unwrap_or_else(|e| panic!("{e}"));

    let _sim = start_staged(&lcnc, &work, &lcnc.join("bin"));
    let mut c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let top = TopSpeed {
        forward: 2000.0,
        reverse: 1500.0,
    };
    assert_eq!(c.capabilities().top_speed, Some(top));
    // `[AXIS_X]`, `[JOINT_0]`, `[AXIS_Z]` and `[JOINT_1]` of the same file; the limit is held
    // to LinuxCNC's own refusal in `intuigui-app/tests/messages_live.rs`
    let limits: Vec<_> = c
        .capabilities()
        .limits
        .iter()
        .map(|l| (l.axis, l.min, l.max))
        .collect();
    assert_eq!(limits, [(Axis::X, -5.0, 67.0), (Axis::Z, -120.0, 280.0)]);
    // `[EMC]MACHINE` of the sim's `configs/modulathe_v2/machine.inc`; no component there
    // knows the load on the motor
    assert_eq!(c.capabilities().machine.as_deref(), Some("ModuLathe v2"));
    let load = c.status().map(|s| s.spindles[0].load_percent);
    assert_eq!(load, Ok(None));
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
        sleep(Duration::from_millis(200));
    }
    let t0 = Instant::now();
    while !c.status().is_ok_and(|s| s.homed.iter().all(|(_, h)| *h)) {
        assert!(t0.elapsed() < Duration::from_secs(60), "not homed");
        sleep(Duration::from_millis(100));
    }
    c.command(&Command::SetMode(OperatingMode::ManualDataInput))
        .unwrap_or_else(|e| panic!("{e}"));

    for (block, turns) in [
        ("S9000 M3", top.forward),
        ("S9000 M4", -top.reverse),
        ("S800 M3", 800.0),
    ] {
        mdi(&mut c, block).unwrap_or_else(|e| panic!("{block}: {e}"));
        let t0 = Instant::now();
        while (speed_out(&mut c) - turns).abs() > 1e-6 {
            assert!(
                t0.elapsed() < Duration::from_secs(5),
                "{block}: {} rpm",
                speed_out(&mut c)
            );
            sleep(Duration::from_millis(20));
        }
    }
    mdi(&mut c, "M5").unwrap_or_else(|e| panic!("{e}"));

    // A block that cannot start now is refused, not kept for later.
    let _ = c.events();
    mdi(&mut c, "G4 P1.5").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        c.status().map(|s| s.program_state),
        Ok(ProgramState::Running)
    );
    let refused = mdi(&mut c, "(MSG,too early)");
    assert!(
        matches!(refused, Err(CommandError::NotAllowed(_))),
        "{refused:?}"
    );
    sleep(Duration::from_secs(2));
    assert_eq!(c.events(), Ok(Vec::new()));
    mdi(&mut c, "(MSG,in time)").unwrap_or_else(|e| panic!("{e}"));
    sleep(Duration::from_millis(300));
    assert_eq!(c.events(), Ok(vec![Event::Message("in time".into())]));
}
