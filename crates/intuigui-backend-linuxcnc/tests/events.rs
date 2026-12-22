//! No error and no operator message is lost when several are queued at once (issues #66,
//! #71), and they arrive in LinuxCNC's order.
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

/// Rounds against the backend. Polled this fast, an earlier read order lost an error by
/// round 5, and two messages back to back lost the first in every round.
const ROUNDS: usize = 40;

/// Two operator messages back to back, a move past the ModuLathe v2 X limit (several
/// errors), and one more message.
const BLOCKS: [&str; 4] = [
    "(MSG,check the chuck)",
    "(MSG,close the door)",
    "G7 G0 X200",
    "(MSG,part done)",
];

fn provoke(c: &mut LinuxCnc, blocks: &[&str]) {
    for block in blocks {
        c.command(&Command::ManualDataInput((*block).into()))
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

/// Provoke and poll as the screen does (status, then events), [`ROUNDS`] times. Each round
/// waits for `expected` events, and at least 250 ms, so that one too many is seen as well; a
/// busy machine may take longer than that to deliver the last one (issue #88).
fn rounds(c: &mut LinuxCnc, blocks: &[&str], expected: usize) -> Vec<Vec<(String, String)>> {
    let mut all = Vec::new();
    for _ in 0..ROUNDS {
        provoke(c, blocks);
        let mut got = Vec::new();
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(250)
            || (got.len() < expected && t0.elapsed() < Duration::from_secs(5))
        {
            c.status().unwrap_or_else(|e| panic!("{e}"));
            for e in c.events().unwrap_or_else(|e| panic!("{e}")) {
                got.push(match e {
                    Event::Error(t) => ("error".to_string(), t.trim().to_string()),
                    Event::Message(t) => ("message".to_string(), t.trim().to_string()),
                });
            }
        }
        all.push(got);
    }
    all
}

#[test]
fn errors_and_messages_all_arrive_in_order() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let _sim = start_sim(&lcnc, &sim, &std::env::temp_dir().join("intuigui-events"));
    let config = LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    };
    let mut c = LinuxCnc::connect(&config).unwrap_or_else(|e| panic!("connect: {e}"));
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

    provoke(&mut c, &BLOCKS);
    let reference = oracle(&lcnc);
    let (errors, messages) = (texts(&reference, "error"), texts(&reference, "message"));
    assert!(errors.len() > 1 && messages.len() == 3, "{reference:?}");
    for (round, got) in rounds(&mut c, &BLOCKS, reference.len()).iter().enumerate() {
        assert_eq!(got, &reference, "round {round}");
    }
    drop(c);

    // Without the look at the queue: still no error lost, and a lone message arrives (#66).
    let mut c = LinuxCnc::connect(&LinuxCncConfig {
        queue_address: None,
        ..config
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    for (round, got) in rounds(&mut c, &[BLOCKS[0], BLOCKS[2]], errors.len() + 1)
        .iter()
        .enumerate()
    {
        assert_eq!(texts(got, "error"), errors, "round {round}");
        assert_eq!(texts(got, "message"), messages[..1], "round {round}");
    }
}
