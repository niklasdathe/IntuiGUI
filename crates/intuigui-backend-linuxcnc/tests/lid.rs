//! The lid of the Intui lathe on LinuxCNC: its state, and the button that opens its latch.
//!
//! Reference: the lid of `linuxcnc-lathe-sim` (its README, "Lid of the Intui lathe"), a
//! running program; its pins are read here with LinuxCNC's own `halcmd`. That a start with the
//! lid open moves nothing follows ISO 14119 (clause **unverified**).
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
use intuigui_protocol::{Command, Event, Lid, MachineStatus, OperatingMode, SpindleDirection};

fn status(c: &mut LinuxCnc) -> MachineStatus {
    c.status().unwrap_or_else(|e| panic!("{e}"))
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
        assert!(t0.elapsed() < Duration::from_secs(20), "{what}: {s:?}");
        sleep(Duration::from_millis(50));
    }
}

/// The operator's hand at the lid.
fn hand(bin: &Path, up: bool) {
    let value = if up { "1" } else { "0" };
    let ok = Process::new(bin.join("halcmd"))
        .args(["setp", "lid-sim.open", value])
        .status()
        .is_ok_and(|s| s.success());
    assert!(ok, "halcmd setp lid-sim.open");
}

#[test]
fn the_lid_opens_from_the_screen_and_holds_the_machine() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let bin = lcnc.join("bin");
    let work = std::env::temp_dir().join("intuigui-lid");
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
    assert_eq!(status(&mut c).lid, Some(Lid::Locked));

    send(
        &mut c,
        &[
            Command::SetMode(OperatingMode::ManualDataInput),
            Command::ManualDataInput("M3 S1000".into()),
        ],
    );
    wait(&mut c, "turning", |s| {
        s.spindles[0].actual_rpm.is_some_and(|r| r > 900.0)
    });
    send(&mut c, &[Command::UnlockLid]);
    hand(&bin, true);
    sleep(Duration::from_millis(500));
    assert_eq!(status(&mut c).lid, Some(Lid::WaitsForStandstill));
    send(&mut c, &[Command::ManualDataInput("M5".into())]);
    wait(&mut c, "open", |s| s.lid == Some(Lid::Open));

    let _ = c.events();
    send(&mut c, &[Command::ManualDataInput("M3 S500".into())]);
    sleep(Duration::from_secs(1));
    let s = status(&mut c);
    assert!(
        s.spindles[0].actual_rpm.is_some_and(|r| r.abs() < 1.0),
        "{s:?}"
    );
    assert_eq!(s.spindles[0].direction, SpindleDirection::Stopped);
    let said = c.events().unwrap_or_else(|e| panic!("{e}"));
    assert!(
        said.iter()
            .any(|e| matches!(e, Event::Error(m) if m.contains("lid is open"))),
        "{said:?}"
    );

    hand(&bin, false);
    wait(&mut c, "shut", |s| s.lid == Some(Lid::Locked));
    sleep(Duration::from_secs(1));
    let s = status(&mut c);
    assert!(
        s.spindles[0].actual_rpm.is_some_and(|r| r.abs() < 1.0),
        "{s:?}"
    );
}
