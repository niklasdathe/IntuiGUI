//! Messages on LinuxCNC (roadmap phase 3.4): every error and operator message that the
//! sim's own runner reports for a set of faulty programs appears in IntuiGUI's log when
//! the same programs are run from the program page.
//!
//! Reference: `runner/run_sim.py` of `linuxcnc-lathe-sim`, which runs each program in its
//! own headless LinuxCNC and reads LinuxCNC's `error_channel` (its JSON `errors` and
//! `messages`). The programs are in `tests/programs/faults/`.
//!
//! IntuiGUI must be the only reader of LinuxCNC's error queue (issue #18): the runner
//! reads it in its own LinuxCNC, run before ours, never alongside.
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them. Also needs a
//! wgpu driver (Mesa), like the other screen tests.

#[path = "../../intuigui-backend-linuxcnc/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::process::Command as Proc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{env_dirs, start_sim};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::log::Kind;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_protocol::{Command, MachineStatus, OperatingMode, ProgramState};

/// The answer to the bar and the zero, asked before a program runs (issue #221).
const HELD: &str = "It is held like this and the zero is set";

type H = Harness<'static, IntuiGui>;

const PROGRAMS: [&str; 5] = [
    "soft_limit",
    "unknown_code",
    "no_feed",
    "message",
    "two_messages",
];

fn faults() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/faults")
}

/// What the runner reports for one program: (errors, messages, M0 pauses).
fn reference(lcnc: &Path, sim: &Path, name: &str) -> (Vec<String>, Vec<String>, u64) {
    let out = Proc::new("python3")
        .arg(sim.join("runner/run_sim.py"))
        .arg("--linuxcnc-dir")
        .arg(lcnc)
        .arg("--ini")
        .arg(sim.join("configs/modulathe_v2/modulathe_v2_headless.ini"))
        .arg("--ngc")
        .arg(faults().join(format!("{name}.ngc")))
        .args(["--timeout", "30"])
        .output()
        .unwrap_or_else(|e| panic!("run_sim.py: {e}"));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("run_sim.py output for {name}: {e}"));
    let list = |k: &str| -> Vec<String> {
        v[k].as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    };
    (
        list("errors"),
        list("messages"),
        v["m00_pauses"].as_u64().unwrap_or(0),
    )
}

fn status(h: &mut H) -> MachineStatus {
    h.state_mut()
        .machine
        .controller_mut()
        .status()
        .unwrap_or_else(|e| panic!("{e}"))
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

fn wait(h: &mut H, what: &str, pred: impl Fn(&MachineStatus) -> bool) {
    let t0 = Instant::now();
    loop {
        sleep(Duration::from_millis(100));
        h.step();
        if pred(&status(h)) {
            return;
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out: {what}");
    }
}

fn logged(h: &H, kind: Kind) -> Vec<String> {
    h.state()
        .machine
        .log()
        .entries()
        .iter()
        .filter(|e| e.kind == kind)
        .map(|e| e.text.trim().to_string())
        .collect()
}

#[test]
fn every_error_the_runner_reports_is_in_the_log() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let refs: Vec<_> = PROGRAMS
        .iter()
        .map(|p| (p, reference(&lcnc, &sim, p)))
        .collect();
    for (p, (errors, messages, _)) in &refs {
        assert!(
            !errors.is_empty() || !messages.is_empty(),
            "{p}: the runner reports nothing, so the check would be empty"
        );
    }

    let _sim = start_sim(&lcnc, &sim, &std::env::temp_dir().join("intuigui-messages"));
    let c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let mut gui = IntuiGui::new(Box::new(c));
    gui.machine.set_program_dir(faults());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        let c = h.state_mut().machine.controller_mut();
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
        sleep(Duration::from_millis(200));
    }
    wait(&mut h, "homed", |s| s.homed.iter().all(|(_, x)| *x));
    press(&mut h, "Program");

    for (p, (errors, messages, pauses)) in &refs {
        let before = h.state().machine.log().entries().len();
        press(&mut h, &format!("{p}.ngc"));
        if h.query_by_label(HELD).is_some() {
            press(&mut h, HELD);
        }
        if h.get_by_label("Run program").accesskit_node().is_disabled() {
            // the page sees this fault itself (issue #148, `readback_live.rs`); the log must
            // still show it when it comes from elsewhere
            let file = std::fs::canonicalize(faults().join(format!("{p}.ngc")))
                .unwrap_or_else(|e| panic!("{e}"));
            for cmd in [
                Command::SetMode(OperatingMode::Automatic),
                Command::OpenProgram(file.display().to_string()),
                Command::Run { from_line: None },
            ] {
                let c = h.state_mut().machine.controller_mut();
                c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
            }
        } else {
            press(&mut h, "Run program");
        }
        for _ in 0..*pauses {
            wait(&mut h, "M0 pause", |s| {
                s.program_state == ProgramState::Paused
            });
            press(&mut h, "Continue");
        }
        wait(&mut h, "program end", |s| {
            s.program_state == ProgramState::Idle
        });
        sleep(Duration::from_millis(500));
        h.step();
        h.step();
        let new = &h.state().machine.log().entries()[before..];
        let got = |k: Kind| -> Vec<String> {
            new.iter()
                .filter(|e| e.kind == k)
                .map(|e| e.text.trim().to_string())
                .collect()
        };
        for e in errors {
            assert!(
                got(Kind::Error).contains(e),
                "{p}: runner error {e:?} not in the log {:?}",
                got(Kind::Error)
            );
        }
        for m in messages {
            assert!(
                got(Kind::Message).contains(m),
                "{p}: runner message {m:?} not in the log {:?}",
                got(Kind::Message)
            );
        }
    }
    eprintln!("errors logged: {:?}", logged(&h, Kind::Error));

    press(&mut h, "Messages");
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        h.step();
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
        img.save(out.join("messages-page-linuxcnc.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }
}
