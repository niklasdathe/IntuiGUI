//! Adding, removing and renaming tools, and tool names that stay whole (issue #101).
//!
//! Reference: LinuxCNC's own view of the table after each change (`linuxcnc.stat.tool_table`,
//! LinuxCNC manual, "Python Interface", read by `tests/oracle/tool_table.py`), and whether it
//! takes the tool with `M61`. The full names are those of the sim's own table file.
//!
//! The machine's folder has a space in its name, and the table is named relative to it.
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command as Proc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{compare, env_dirs, python_env, settled, stage_sim, start_staged};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig, parse};
use intuigui_controller::Controller;
use intuigui_protocol::{Command, CommandError, OperatingMode, ToolEntry, ToolValues};

/// Number, X offset and nose radius of every tool, as LinuxCNC holds them.
fn oracle(lcnc: &Path) -> Vec<(u32, f64, f64)> {
    let mut cmd = Proc::new("python3");
    cmd.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle/tool_table.py"));
    python_env(&mut cmd, lcnc);
    let out = cmd.output().unwrap_or_else(|e| panic!("oracle: {e}"));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let mut tools: Vec<_> = v
        .as_array()
        .unwrap_or_else(|| panic!("oracle: {v}"))
        .iter()
        .map(|t| {
            let f = |k: &str| t[k].as_f64().unwrap_or(f64::NAN);
            let number = t["number"].as_u64().unwrap_or(0);
            (
                u32::try_from(number).unwrap_or(0),
                f("x_offset"),
                f("nose_radius"),
            )
        })
        .collect();
    tools.sort_by_key(|t| t.0);
    tools
}

fn table(c: &mut LinuxCnc) -> Vec<ToolEntry> {
    let mut t = c.tool_table().unwrap_or_else(|e| panic!("{e}"));
    t.sort_by_key(|t| t.number);
    t
}

fn names(t: &[ToolEntry]) -> Vec<(u32, String)> {
    t.iter().map(|t| (t.number, t.comment.clone())).collect()
}

/// Our table, LinuxCNC's table and the names in the file agree.
fn agree(step: &str, c: &mut LinuxCnc, lcnc: &Path, file: &Path, expected: &[(u32, String)]) {
    let ours = table(c);
    assert_eq!(names(&ours), expected, "{step}");
    let theirs = oracle(lcnc);
    assert_eq!(ours.len(), theirs.len(), "{step}: {ours:?} {theirs:?}");
    for (a, b) in ours.iter().zip(&theirs) {
        assert_eq!(a.number, b.0, "{step}");
        assert!((a.x_offset - b.1).abs() < 1e-6, "{step}: {a:?} {b:?}");
        assert!((a.nose_radius - b.2).abs() < 1e-6, "{step}: {a:?} {b:?}");
    }
    let bytes = std::fs::read(file).unwrap_or_default();
    let text = String::from_utf8(bytes).unwrap_or_else(|e| panic!("{step}: {e}"));
    let mut in_file = names(&parse::tool_table(&text));
    in_file.sort();
    assert_eq!(in_file, expected, "{step}: file");
}

#[test]
fn tools_come_and_go_and_names_stay_whole() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let work = std::env::temp_dir().join("intuigui tool names");
    stage_sim(&sim, &work, "linuxcncrsh");
    let file = work.join("tool.tbl");
    let ini = work.join("m.ini");
    let text = std::fs::read_to_string(&ini).unwrap_or_default();
    let absolute = file.display().to_string();
    assert!(text.contains(&absolute));
    std::fs::write(&ini, text.replace(&absolute, "tool.tbl")).unwrap_or_else(|e| panic!("{e}"));
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o664))
        .unwrap_or_else(|e| panic!("{e}"));
    let original = std::fs::read_to_string(&file).unwrap_or_default();

    let sim = start_staged(&lcnc, &work, &lcnc.join("bin"));
    let mut c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let add = |number, name: &str| Command::AddTool {
        number,
        name: name.into(),
    };
    let refused = |r: Result<(), CommandError>| {
        assert!(matches!(r, Err(CommandError::NotAllowed(_))), "{r:?}");
    };
    // The machine is off: the file must not change without LinuxCNC reading it.
    refused(c.command(&add(17, "too early")));
    assert_eq!(std::fs::read_to_string(&file).unwrap_or_default(), original);

    let run = |c: &mut LinuxCnc, cmd: Command| {
        c.command(&cmd).unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
        sleep(Duration::from_millis(200));
    };
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        run(&mut c, cmd);
    }
    let t0 = Instant::now();
    while !c.status().is_ok_and(|s| s.homed.iter().all(|(_, h)| *h)) {
        assert!(t0.elapsed() < Duration::from_secs(60), "not homed");
        sleep(Duration::from_millis(100));
    }
    run(&mut c, Command::SetMode(OperatingMode::ManualDataInput));
    let mut expected = names(&table(&mut c));
    assert_eq!(expected.len(), 16);
    agree("start", &mut c, &lcnc, &file, &expected);

    // The 39th byte falls inside a letter.
    let long = format!("{}ß Übermaß ; Gewindedrehmeißel", "x".repeat(38));
    run(&mut c, add(17, &long));
    run(&mut c, add(99_999, "the last number"));
    expected.push((17, long));
    expected.push((99_999, "the last number".into()));
    agree("added", &mut c, &lcnc, &file, &expected);
    refused(c.command(&add(17, "twice")));
    refused(c.command(&add(100_000, "too high")));
    refused(c.command(&add(18, "two\nlines")));

    // LinuxCNC writes the table, and with it cuts every long name.
    run(&mut c, Command::ToolInPlace(17));
    assert_eq!(c.status().map(|s| s.tool), Ok(Some(17)));
    run(
        &mut c,
        Command::SetTool(ToolValues {
            number: 17,
            x_offset: 1.25,
            z_offset: -2.0,
            x_wear: 0.0,
            z_wear: 0.0,
            nose_radius: 0.4,
            orientation: 2,
        }),
    );
    let cut = String::from_utf8_lossy(&std::fs::read(&file).unwrap_or_default()).to_string();
    assert!(
        !cut.contains("Gewindedrehmeißel"),
        "LinuxCNC keeps long names now"
    );
    assert_eq!(
        names(&table(&mut c)),
        expected,
        "whole on the screen at once"
    );
    sleep(Duration::from_millis(200));
    agree("written by LinuxCNC", &mut c, &lcnc, &file, &expected);

    run(
        &mut c,
        Command::RenameTool {
            number: 1,
            name: "roughing".into(),
        },
    );
    expected[0].1 = "roughing".into();
    agree("renamed", &mut c, &lcnc, &file, &expected);

    refused(c.command(&Command::RemoveTool(17)));
    refused(c.command(&Command::RemoveTool(40)));
    run(&mut c, Command::RemoveTool(3));
    expected.retain(|(n, _)| *n != 3);
    agree("removed", &mut c, &lcnc, &file, &expected);
    let _ = c.command(&Command::ToolInPlace(3));
    sleep(Duration::from_millis(300));
    assert_eq!(c.status().map(|s| s.tool), Ok(Some(17)), "T3 is gone");

    let mode = std::fs::metadata(&file).map(|m| m.permissions().mode() & 0o777);
    assert_eq!(mode.ok(), Some(0o664));
    let left: Vec<_> = std::fs::read_dir(&work)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.contains("intuigui-"))
        .collect();
    assert!(left.is_empty(), "{left:?}");

    // LinuxCNC ends without its own clean-up, with the offsets of T17 in use, and starts again
    // without a tool: the position does not have the old offsets in it.
    drop(c);
    drop(sim);
    let _sim = start_staged(&lcnc, &work, &lcnc.join("bin"));
    let mut c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let status = settled(&mut c);
    let mut oracle = Proc::new("python3");
    oracle
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle/stat.py"))
        .arg("XZ");
    python_env(&mut oracle, &lcnc);
    let out = oracle.output().unwrap_or_else(|e| panic!("oracle: {e}"));
    let stat = serde_json::from_slice(&out.stdout).unwrap_or_default();
    compare("after a crash", &status, &stat);
}
