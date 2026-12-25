//! The controller's tool table (IntuiGUI issue #59, roadmap 5.2) against LinuxCNC's own.
//!
//! Reference: LinuxCNC's Python interface (`linuxcnc.stat.tool_table`, LinuxCNC manual,
//! "Python Interface"), read by `tests/oracle/tool_table.py`, on the sim's ModuLathe v2
//! table; then again after `G10 L1` changes a tool (LinuxCNC G-code reference, "G10 L1
//! Set Tool Table"), which LinuxCNC writes back to the table file.
//!
//! Then the set-up session of the conformance suite (tool in place, touch-off, zero points;
//! issue #96): after it the table, the offsets and the positions equal `linuxcnc.stat`, and
//! its checkpoints are the reference the mock backend is held to. Re-record them with
//! `INTUIGUI_RECORD_CONFORMANCE=1`.
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them.

mod common;

use std::path::Path;
use std::process::Command as Proc;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{compare, env_dirs, python_env, start_sim};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_controller::Controller;
use intuigui_controller::conformance::{self, Scenario, SetupCheckpoint};
use intuigui_protocol::{
    Axis, Command, MachineState, OperatingMode, ProgramState, ToolEntry, ToolValues,
};

/// One LinuxCNC at a time.
static ONE: Mutex<()> = Mutex::new(());

fn oracle(lcnc: &Path) -> Vec<serde_json::Value> {
    match run_oracle(lcnc, "tool_table.py") {
        serde_json::Value::Array(tools) => tools,
        other => panic!("oracle: {other}"),
    }
}

fn run_oracle(lcnc: &Path, script: &str) -> serde_json::Value {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/oracle")
        .join(script);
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
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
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

/// Wear (issue #137): LinuxCNC's own table and active offset hold the tool's own offset and
/// its wear together, and the share that is wear lasts until the tool is set anew.
fn wear_on_linuxcnc(
    c: &mut LinuxCnc,
    lcnc: &Path,
    work: &Path,
    check: &dyn Fn(&mut LinuxCnc, &str),
) {
    let send = |c: &mut LinuxCnc, cmd: Command| {
        c.command(&cmd).unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    };
    let t1 = |c: &mut LinuxCnc| {
        let table = c.tool_table().unwrap_or_else(|e| panic!("{e}"));
        table
            .into_iter()
            .find(|t| t.number == 1)
            .unwrap_or_else(|| panic!("no T1"))
    };
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let worn = ToolValues {
        number: 1,
        x_offset: 6.1 - 0.04,
        z_offset: 3.0 + 0.05,
        x_wear: -0.04,
        z_wear: 0.05,
        nose_radius: 0.4,
        orientation: 2,
    };
    send(c, Command::ToolInPlace(1));
    // inch and diameter modes change how the block is written, not what it means
    for mode in ["G20 G7", "G21 G8", "G21 G7"] {
        send(c, Command::ManualDataInput(mode.into()));
        send(c, Command::SetTool(worn));
        // straight away, without waiting for a later look
        let t = t1(c);
        assert!(near(t.x_wear, -0.04) && near(t.z_wear, 0.05), "{t:?}");
        assert!(near(t.own_offset(Axis::X), 6.1), "{t:?}");
        assert!(near(t.own_offset(Axis::Z), 3.0), "{t:?}");
        // in `G20` the zero point comes back in rounded inches, so only the table is compared
        if mode.starts_with("G20") {
            wait_idle(c);
            same(mode, &c.tool_table().unwrap_or_default(), &oracle(lcnc));
        } else {
            check(c, mode);
        }
    }
    // what LinuxCNC says it uses: the sum
    let stat = oracle(lcnc);
    let Some(theirs) = stat.iter().find(|t| t["number"] == 1) else {
        panic!("no T1 in {stat:?}")
    };
    assert!(near(theirs["x_offset"].as_f64().unwrap_or(f64::NAN), 6.06));
    assert!(near(theirs["z_offset"].as_f64().unwrap_or(f64::NAN), 3.05));

    // The next connection finds the wear again.
    let mut again = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    assert!(near(t1(&mut again).x_wear, -0.04));
    drop(again);

    // A refused tool leaves the wear file as it was.
    let refused = c.command(&Command::SetTool(ToolValues { number: 40, ..worn }));
    assert!(refused.is_err(), "{refused:?}");
    let _ = c.events();
    let file = std::fs::read_dir(work)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .find(|p| p.to_string_lossy().ends_with(".wear"));
    let Some(file) = file else {
        panic!("no wear file in {}", work.display())
    };
    let text = std::fs::read_to_string(file).unwrap_or_default();
    assert!(text.contains("T1 ") && !text.contains("T40"), "{text}");

    // Set by something else, here a typed block: that axis has no wear any more.
    send(c, Command::ManualDataInput("G10 L1 P1 X13".into()));
    wait_idle(c);
    sleep(Duration::from_millis(300));
    let t = t1(c);
    assert!(near(t.x_offset, 6.5) && t.x_wear == 0.0, "{t:?}");
    assert!(near(t.z_wear, 0.05), "{t:?}");
    send(
        c,
        Command::TouchOffTool {
            axis: Axis::Z,
            position: 1.0,
        },
    );
    check(c, "touch-off of a worn tool");
    assert_eq!(t1(c).z_wear, 0.0);
}

#[test]
fn setting_up_tools_and_zero_points_matches_linuxcnc_stat() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let work = std::env::temp_dir().join("intuigui-set-up");
    let _sim = start_sim(&lcnc, &sim, &work);
    let mut c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let sc = Scenario {
        program: String::new(),
        timeout: Duration::from_secs(60),
        poll: Duration::from_millis(50),
    };
    let got = conformance::run_setup(&mut c, &sc).unwrap_or_else(|f| panic!("{f:?}"));

    // LinuxCNC's own account of where the session ended, then of one more touch-off with a
    // tool in place (the session ends without one).
    let check = |c: &mut LinuxCnc, step: &str| {
        let status = common::settled(c);
        compare(step, &status, &run_oracle(&lcnc, "stat.py"));
        let table = c.tool_table().unwrap_or_else(|e| panic!("{e}"));
        same(step, &table, &oracle(&lcnc));
    };
    check(&mut c, "after the session");
    for cmd in [
        Command::ToolInPlace(2),
        Command::TouchOffTool {
            axis: Axis::X,
            position: 9.876,
        },
    ] {
        c.command(&cmd).unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    }
    check(&mut c, "one more touch-off");
    let s = c.status().unwrap_or_else(|e| panic!("{e}"));
    assert!((s.work_position[0].1 - 9.876).abs() < 1e-6, "{s:?}");

    // Straight after a tool change a touch-off goes to the new tool, not the one before.
    for round in 0..30_u32 {
        let position = f64::from(round);
        for cmd in [
            Command::ToolInPlace(1 + round % 2),
            Command::TouchOffTool {
                axis: Axis::X,
                position,
            },
        ] {
            c.command(&cmd).unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
        }
    }
    check(&mut c, "touch-offs straight after tool changes");
    let x = |c: &mut LinuxCnc, n: u32| {
        let table = c.tool_table().unwrap_or_default();
        table
            .iter()
            .find(|t| t.number == n)
            .map_or(f64::NAN, |t| t.x_offset)
    };
    // Position 28 for T1 and 29 for T2, at the same place.
    let between = x(&mut c, 1) - x(&mut c, 2);
    assert!((between - 1.0).abs() < 1e-6, "{between}");
    wear_on_linuxcnc(&mut c, &lcnc, &work, &check);
    let _ = c.shutdown();

    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../intuigui-controller/tests/reference/conformance/setup_modulathe_v2.json");
    if std::env::var_os("INTUIGUI_RECORD_CONFORMANCE").is_some() {
        let text = serde_json::to_string_pretty(&got).unwrap_or_default();
        std::fs::write(&file, text + "\n").unwrap_or_else(|e| panic!("write: {e}"));
        return;
    }
    let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("read: {e}"));
    let reference: Vec<SetupCheckpoint> =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse: {e}"));
    let d = conformance::differences(&reference, &got);
    assert!(d.is_empty(), "{}", d.join("\n"));
}
