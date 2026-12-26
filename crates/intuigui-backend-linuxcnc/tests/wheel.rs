//! Manual machining with the hand wheel on LinuxCNC, as the screen sees and sets it.
//!
//! Reference: the component `wheel` of `linuxcnc-lathe-sim` (its README, "Manual machining with
//! the hand wheel of the Intui lathe"), a running program; the wheel is turned here with
//! LinuxCNC's own `halcmd`. Way = clicks × step, on X of the diameter (`motion(9)`).
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them.

mod common;

use std::path::Path;
use std::process::Command as Process;
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{env_dirs, stage_machine, start_staged};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_controller::Controller;
use intuigui_protocol::{
    Axis, BarMaterial, BarState, Command, HandWheel, MachineStatus, OperatingMode, ProgramState,
    Stock, WheelHold, WheelSetting,
};

fn status(c: &mut LinuxCnc) -> MachineStatus {
    c.status().unwrap_or_else(|e| panic!("{e}"))
}

fn wheel(c: &mut LinuxCnc) -> HandWheel {
    status(c).wheel.unwrap_or_else(|| panic!("no wheel"))
}

fn send(c: &mut LinuxCnc, commands: &[Command]) {
    for cmd in commands {
        c.command(cmd).unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
        sleep(Duration::from_millis(200));
    }
}

fn wait(c: &mut LinuxCnc, what: &str, mut is: impl FnMut(&MachineStatus) -> bool) {
    let t0 = Instant::now();
    loop {
        let s = status(c);
        if is(&s) {
            return;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "{what}: {s:?} {:?}",
            c.events()
        );
        sleep(Duration::from_millis(50));
    }
}

fn setp(bin: &Path, pin: &str, value: i32) {
    let ok = Process::new(bin.join("halcmd"))
        .args(["setp", pin, &value.to_string()])
        .status()
        .is_ok_and(|s| s.success());
    assert!(ok, "halcmd setp {pin}");
}

fn at(c: &mut LinuxCnc, axis: Axis) -> f64 {
    let s = status(c);
    let found = s.machine_position.iter().find(|(a, _)| *a == axis);
    found.map_or(f64::NAN, |(_, v)| *v)
}

#[test]
fn the_wheel_is_set_and_read_from_the_screen() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let bin = lcnc.join("bin");
    let work = std::env::temp_dir().join("intuigui-wheel");
    stage_machine(&sim, &work, "linuxcncrsh", "intui_lathe");
    let _sim = start_staged(&lcnc, &work, &bin);
    let mut c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(bin.clone()),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    send(
        &mut c,
        &[
            Command::ResetEmergencyStop,
            Command::PowerOn,
            Command::HomeAll,
        ],
    );
    wait(&mut c, "homed", |s| s.homed.iter().all(|(_, h)| *h));
    send(
        &mut c,
        &[
            Command::SetMode(OperatingMode::ManualDataInput),
            Command::ManualDataInput("G53 G0 X120 Z100".into()),
        ],
    );
    // X is typed as a diameter (`G7`); the turret turns only from X 104 outwards
    wait(&mut c, "at X 120", |s| {
        s.machine_position
            .iter()
            .any(|(a, v)| *a == Axis::X && (v - 60.0).abs() < 1e-3)
            && s.velocity == Some(0.0)
    });
    send(&mut c, &[Command::ManualDataInput("T1 M6 G43".into())]);
    wait(&mut c, "T1", |s| {
        s.tool == Some(1) && s.program_state == ProgramState::Idle
    });
    sleep(Duration::from_secs(1));
    let w = wheel(&mut c);
    assert!(
        !w.on && w.safe && w.axis.is_none() && w.bar == BarState::Unknown,
        "{w:?}"
    );

    let steel = |diameter, length| Stock {
        diameter,
        length,
        material: BarMaterial::Aluminium,
    };
    send(
        &mut c,
        &[
            Command::SetWheel(WheelSetting::On(true)),
            Command::SetWheel(WheelSetting::Step(0.1)),
        ],
    );
    setp(&bin, "wheel.on-x", 1);
    wait(&mut c, "no bar", |s| {
        s.wheel
            .as_ref()
            .is_some_and(|w| w.held == Some(WheelHold::NoBar))
    });
    assert!(
        c.command(&Command::SetWheel(WheelSetting::NewBar(steel(500.0, 50.0))))
            .is_err()
    );
    send(
        &mut c,
        &[Command::SetWheel(WheelSetting::NewBar(steel(30.0, 50.0)))],
    );
    let w = wheel(&mut c);
    assert_eq!(
        (w.on, w.axis, w.bar),
        (true, Some(Axis::X), BarState::Known)
    );
    assert_eq!(w.stock, steel(30.0, 50.0));
    assert_eq!(w.held, None);

    // ten clicks of 0.1 on the diameter: 0.5 mm of the radius
    let x = at(&mut c, Axis::X);
    setp(&bin, "wheel.counts", -10);
    sleep(Duration::from_secs(1));
    assert!((at(&mut c, Axis::X) - (x - 0.5)).abs() < 1e-3);

    // a typed spindle command leaves manual mode; the way back must bring the wheel back too
    send(
        &mut c,
        &[
            Command::SetMode(OperatingMode::ManualDataInput),
            Command::ManualDataInput("M3 S1000".into()),
        ],
    );
    wait(&mut c, "turning", |s| {
        s.program_state == ProgramState::Idle && s.spindles[0].actual_rpm.is_some_and(|r| r > 900.0)
    });
    send(&mut c, &[Command::SetMode(OperatingMode::Manual)]);
    setp(&bin, "wheel.counts", 0);
    sleep(Duration::from_secs(1));
    assert!(
        (at(&mut c, Axis::X) - x).abs() < 1e-3,
        "{:?}",
        wheel(&mut c)
    );

    // on to the end of the travel
    let mut counts = 0;
    wait(&mut c, "end", |s| {
        counts += 10;
        setp(&bin, "wheel.counts", counts);
        s.wheel
            .as_ref()
            .is_some_and(|w| w.held == Some(WheelHold::EndOfTravel))
    });
    send(&mut c, &[Command::SetWheel(WheelSetting::On(false))]);
    assert!(!wheel(&mut c).on);
}
