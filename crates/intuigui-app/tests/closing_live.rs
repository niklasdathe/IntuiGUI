//! IntuiGUI and LinuxCNC end together (issue #87).
//!
//! Reference: LinuxCNC itself on the ModuLathe v2 of `linuxcnc-lathe-sim`: `linuxcnc.stat`
//! (LinuxCNC manual, "Python Interface") for the turning spindle, and that nobody listens
//! on `linuxcncrsh`'s port and LinuxCNC starts again on the same computer for its end.
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them. With
//! `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/closing.png`,
//! `closing-spindle.png` and `linuxcnc-ended.png`.

#[path = "../../intuigui-backend-linuxcnc/tests/common/mod.rs"]
mod common;

use std::net::TcpStream;
use std::path::Path;
use std::process::Command as Proc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{env_dirs, python_env, start_sim};
use egui::{ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_protocol::{Command, CommandError, SpindleDirection};

type H = Harness<'static, IntuiGui>;

fn page(lcnc: &Path) -> H {
    let c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(
            |ui, app: &mut IntuiGui| app.ui(ui),
            IntuiGui::new(Box::new(c)),
        );
    h.step();
    h
}

fn command(h: &mut H, c: Command) {
    h.state_mut()
        .machine
        .controller_mut()
        .command(&c)
        .unwrap_or_else(|e| panic!("{e}"));
    sleep(Duration::from_millis(300));
    h.step();
}

/// `linuxcnc.stat`'s spindle direction, as the backend's oracle writes it.
fn spindle(lcnc: &Path) -> String {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../intuigui-backend-linuxcnc/tests/oracle/stat.py");
    let mut cmd = Proc::new("python3");
    cmd.arg(script).arg("XZ");
    python_env(&mut cmd, lcnc);
    let out = cmd.output().unwrap_or_else(|e| panic!("oracle: {e}"));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    v["spindle_direction"].as_str().unwrap_or("").to_string()
}

fn listening() -> bool {
    TcpStream::connect("127.0.0.1:5007").is_ok()
}

/// Whether a process of the LinuxCNC started from `work` runs (`pgrep(1)`).
fn processes(work: &Path) -> bool {
    Proc::new("pgrep")
        .arg("-f")
        .arg(format!("[-]ini {}", work.display()))
        .output()
        .is_ok_and(|o| !o.stdout.is_empty())
}

fn shot(h: &mut H, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_none() {
        return;
    }
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
    img.save(dir.join(format!("{name}.png")))
        .unwrap_or_else(|e| panic!("save: {e}"));
}

/// Step until the window closes by itself.
fn closes(h: &mut H, within: Duration) {
    let t0 = Instant::now();
    loop {
        h.step();
        let out = h.output().viewport_output.get(&ViewportId::ROOT);
        if out.is_some_and(|v| v.commands.contains(&ViewportCommand::Close)) {
            return;
        }
        assert!(t0.elapsed() < within, "the window stays");
        sleep(Duration::from_millis(20));
    }
}

#[test]
fn intuigui_and_linuxcnc_end_together() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let work = std::env::temp_dir().join("intuigui-closing");
    const END: &str = "End LinuxCNC and close";

    // The window ends LinuxCNC, but not while the spindle turns.
    let running = start_sim(&lcnc, &sim, &work);
    let mut h = page(&lcnc);
    command(&mut h, Command::ResetEmergencyStop);
    command(&mut h, Command::PowerOn);
    let turn = |direction| Command::Spindle {
        spindle: 0,
        direction,
    };
    command(&mut h, turn(SpindleDirection::Clockwise));
    assert_eq!(spindle(&lcnc), "Clockwise");
    h.input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    h.step();
    h.step();
    assert!(h.get_by_label(END).accesskit_node().is_disabled());
    shot(&mut h, "closing-spindle");
    let refused = h.state_mut().machine.controller_mut().shut_down();
    assert!(
        matches!(refused, Err(CommandError::NotAllowed(_))),
        "{refused:?}"
    );
    assert!(listening());
    command(&mut h, turn(SpindleDirection::Stopped));
    assert_eq!(spindle(&lcnc), "Stopped");
    // It still runs down.
    assert!(h.get_by_label(END).accesskit_node().is_disabled());
    let t0 = Instant::now();
    while h.get_by_label(END).accesskit_node().is_disabled() {
        assert!(t0.elapsed() < Duration::from_secs(20), "still not at rest");
        sleep(Duration::from_millis(50));
        h.step();
    }
    // The question gets smaller without the note; press where the button then is.
    h.run_steps(3);
    shot(&mut h, "closing");
    h.get_by_label(END).click();
    closes(&mut h, Duration::from_secs(15));
    assert!(!listening());
    // LinuxCNC's own start script stops the rest, before the test cleans up.
    let t0 = Instant::now();
    while processes(&work) {
        assert!(t0.elapsed() < Duration::from_secs(15), "LinuxCNC runs on");
        sleep(Duration::from_millis(100));
    }
    drop(h);
    drop(running);

    // LinuxCNC starts again, and the window follows when it ends from elsewhere.
    let running = start_sim(&lcnc, &sim, &work);
    let mut h = page(&lcnc);
    let other = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    other.shutdown().unwrap_or_else(|e| panic!("{e}"));
    let t0 = Instant::now();
    while h.query_by_label("LinuxCNC has ended").is_none() {
        assert!(t0.elapsed() < Duration::from_secs(15), "end not noticed");
        sleep(Duration::from_millis(50));
        h.step();
    }
    h.step();
    shot(&mut h, "linuxcnc-ended");
    closes(&mut h, Duration::from_secs(10));
    drop(running);
}
