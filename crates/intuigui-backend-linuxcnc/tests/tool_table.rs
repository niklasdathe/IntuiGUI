//! The controller's tool table (IntuiGUI issue #59, roadmap 5.2) against LinuxCNC's own.
//!
//! Reference: LinuxCNC's Python interface (`linuxcnc.stat.tool_table`, LinuxCNC manual,
//! "Python Interface"), read by `tests/oracle/tool_table.py`, on the sim's ModuLathe v2
//! table; then again after `G10 L1` changes a tool (LinuxCNC G-code reference, "G10 L1
//! Set Tool Table"), which LinuxCNC writes back to the table file.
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
use intuigui_protocol::{Command, MachineState, OperatingMode, ProgramState, ToolEntry};

fn oracle(lcnc: &Path) -> Vec<serde_json::Value> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle/tool_table.py");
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

fn same(step: &str, ours: &[ToolEntry], theirs: &[serde_json::Value]) {
    let mut ours: Vec<_> = ours.iter().collect();
    ours.sort_by_key(|t| t.number);
    let mut theirs: Vec<_> = theirs.iter().collect();
    theirs.sort_by_key(|t| t["number"].as_u64());
    assert_eq!(ours.len(), theirs.len(), "{step}: {ours:?} vs {theirs:?}");
    for (a, b) in ours.iter().zip(theirs) {
        let f = |k: &str| b[k].as_f64().unwrap_or(f64::NAN);
        assert_eq!(
            u64::from(a.number),
            b["number"].as_u64().unwrap_or(0),
            "{step}"
        );
        // the file holds six decimals (as LinuxCNC writes it)
        for (what, x, y) in [
            ("x offset", a.x_offset, f("x_offset")),
            ("z offset", a.z_offset, f("z_offset")),
            ("nose radius", a.nose_radius, f("nose_radius")),
        ] {
            assert!(
                (x - y).abs() < 1e-6,
                "{step}: T{} {what} {x} vs {y}",
                a.number
            );
        }
        assert_eq!(
            a.orientation.map(u64::from),
            b["orientation"].as_u64(),
            "{step}: T{} orientation",
            a.number
        );
    }
}

fn wait_idle(c: &mut LinuxCnc) {
    let t0 = Instant::now();
    loop {
        let s = c.status().unwrap_or_else(|e| panic!("{e}"));
        if s.program_state == ProgramState::Idle {
            return;
        }
        assert!(t0.elapsed() < Duration::from_secs(30), "not idle: {s:?}");
        sleep(Duration::from_millis(50));
    }
}

#[test]
fn tool_table_matches_linuxcnc_stat() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let work = std::env::temp_dir().join("intuigui-tool-table");
    let _sim = start_sim(&lcnc, &sim, &work);
    let mut c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));

    let table = c.tool_table().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(table.len(), 16, "{table:?}");
    same("start", &table, &oracle(&lcnc));

    // G10 L1: T2's nose radius and X offset change; LinuxCNC writes the file.
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::SetMode(OperatingMode::Manual),
        Command::HomeAll,
    ] {
        c.command(&cmd).unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
        sleep(Duration::from_millis(200));
    }
    let t0 = Instant::now();
    while !c
        .status()
        .is_ok_and(|s| s.state == MachineState::On && s.homed.iter().all(|(_, h)| *h))
    {
        assert!(t0.elapsed() < Duration::from_secs(30), "not homed");
        sleep(Duration::from_millis(100));
    }
    c.command(&Command::SetMode(OperatingMode::ManualDataInput))
        .unwrap_or_else(|e| panic!("{e}"));
    c.command(&Command::ManualDataInput("G10 L1 P2 R0.3 X1.5".into()))
        .unwrap_or_else(|e| panic!("{e}"));
    wait_idle(&mut c);
    sleep(Duration::from_millis(300));
    let table = c.tool_table().unwrap_or_else(|e| panic!("{e}"));
    let Some(t2) = table.iter().find(|t| t.number == 2) else {
        panic!("no T2 in {table:?}")
    };
    assert!((t2.nose_radius - 0.3).abs() < 1e-6, "{t2:?}");
    same("after G10 L1", &table, &oracle(&lcnc));

    let _ = c.shutdown();
}
