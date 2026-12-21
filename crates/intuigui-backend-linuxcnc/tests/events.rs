//! No controller error is lost while the queue also holds an operator message (issue #66).
//!
//! Reference: LinuxCNC's Python interface (`linuxcnc.error_channel`, LinuxCNC manual,
//! "Python Interface"), read by `tests/oracle/errors.py` for the same two MDI blocks. The
//! queue has one reader at a time (issue #18): the oracle reads the first round, the
//! backend every later one.
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them.

mod common;

use std::path::Path;
use std::process::Command as Proc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{env_dirs, python_env, start_sim};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_controller::Controller;
use intuigui_protocol::{Command, Event, OperatingMode};

/// Rounds against the backend. Polled this fast, the old read order lost an error by
/// round 5.
const ROUNDS: usize = 40;

/// An operator message, then a move past the ModuLathe v2 X limit (several errors).
fn provoke(c: &mut LinuxCnc) {
    for block in ["(MSG,check the chuck)", "G7 G0 X200"] {
        c.command(&Command::ManualDataInput(block.into()))
            .unwrap_or_else(|e| panic!("{block}: {e}"));
    }
}

fn oracle(lcnc: &Path) -> Vec<(String, String)> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle/errors.py");
    let mut cmd = Proc::new("python3");
    cmd.arg(script);
    python_env(&mut cmd, lcnc);
    let out = cmd.output().unwrap_or_else(|e| panic!("oracle: {e}"));
    assert!(
        out.status.success(),
        "oracle failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap_or_default()
}

fn texts(all: &[(String, String)], kind: &str) -> Vec<String> {
    all.iter()
        .filter(|(k, _)| k == kind)
        .map(|(_, t)| t.clone())
        .collect()
}

#[test]
fn errors_behind_a_message_all_arrive() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let _sim = start_sim(&lcnc, &sim, &std::env::temp_dir().join("intuigui-events"));
    let mut c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
        sleep(Duration::from_millis(200));
    }
    let t0 = Instant::now();
    while !c
        .status()
        .is_ok_and(|s| s.homed.iter().all(|(_, homed)| *homed))
    {
        assert!(t0.elapsed() < Duration::from_secs(60), "not homed");
        sleep(Duration::from_millis(100));
    }
    c.command(&Command::SetMode(OperatingMode::ManualDataInput))
        .unwrap_or_else(|e| panic!("{e}"));
    sleep(Duration::from_millis(200));

    provoke(&mut c);
    let reference = oracle(&lcnc);
    let (errors, messages) = (texts(&reference, "error"), texts(&reference, "message"));
    assert!(errors.len() > 1 && messages.len() == 1, "{reference:?}");

    for round in 0..ROUNDS {
        provoke(&mut c);
        let mut got = Vec::new();
        // As the screen polls: status, then events.
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(250) {
            c.status().unwrap_or_else(|e| panic!("{e}"));
            for e in c.events().unwrap_or_else(|e| panic!("{e}")) {
                got.push(match e {
                    Event::Error(t) => ("error".to_string(), t.trim().to_string()),
                    Event::Message(t) => ("message".to_string(), t.trim().to_string()),
                });
            }
        }
        assert_eq!(texts(&got, "error"), errors, "round {round}");
        assert_eq!(texts(&got, "message"), messages, "round {round}");
    }
}
