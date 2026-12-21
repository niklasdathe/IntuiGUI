//! The browser demo (`intuigui_app::demo`, deployed to GitHub Pages): its programs and
//! its first screen.
//!
//! Reference: the soft limits of the ModuLathe v2 in `linuxcnc-lathe-sim` (X -5..67
//! radius, Z -120..280, as `MockConfig::modulathe_v2` records them) and LinuxCNC's
//! documented G-code (G7 diameter mode, M3/M5/M8/M9, M30). A demo program must run to
//! its end on the mock without an error. No outside reference fixes the demo screen
//! itself: the screen part is a regression test.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/web-demo.png`.

use std::path::Path;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, demo, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_controller::Controller;
use intuigui_protocol::{Command, Event, OperatingMode, ProgramState};

fn ok(c: &mut MockLathe, cmd: Command) {
    c.command(&cmd).unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
}

#[test]
fn every_demo_program_runs_to_its_end_without_an_error() {
    for (name, text) in demo::PROGRAMS {
        let mut c = MockLathe::with_manual_clock(MockConfig::modulathe_v2());
        c.add_program(format!("/demo/{name}"), text);
        ok(&mut c, Command::ResetEmergencyStop);
        ok(&mut c, Command::PowerOn);
        ok(&mut c, Command::HomeAll);
        c.advance(Duration::from_secs(2));
        ok(&mut c, Command::SetMode(OperatingMode::Automatic));
        ok(&mut c, Command::OpenProgram(format!("/demo/{name}")));
        ok(&mut c, Command::Run { from_line: None });
        let mut ran = false;
        for _ in 0..2000 {
            c.advance(Duration::from_millis(100));
            let s = c.status().unwrap_or_else(|e| panic!("{e}"));
            ran |= s.program_state == ProgramState::Running;
            if ran && s.program_state == ProgramState::Idle {
                break;
            }
        }
        let s = c.status().unwrap_or_else(|e| panic!("{e}"));
        assert!(ran, "{name} never started");
        assert_eq!(s.program_state, ProgramState::Idle, "{name} did not end");
        let errors: Vec<Event> = c
            .events()
            .unwrap_or_else(|e| panic!("{e}"))
            .into_iter()
            .filter(|e| matches!(e, Event::Error(_)))
            .collect();
        assert!(errors.is_empty(), "{name}: {errors:?}");
    }
}

#[test]
fn the_demo_says_it_is_a_demo_and_lists_its_programs() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), demo::demo_app());
    h.step();
    h.get_by_label(demo::NOTICE);
    h.get_by_label("Program").click();
    h.step();
    h.step();
    h.get_by_label(demo::NOTICE);
    h.get_by_label("shaft.ngc").click();
    h.step();
    h.step();
    h.get_by_label("; IntuiGUI browser demo: a stepped shaft from 30 mm bar.");
    // The mock opens the program from memory: the browser has no files.
    let c = h.state_mut().machine.controller_mut();
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::SetMode(OperatingMode::Automatic),
        Command::OpenProgram("/demo/shaft.ngc".into()),
    ] {
        c.command(&cmd).unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    }
    h.step();
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        img.save(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/web-demo.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }
}

#[test]
fn twin_opens_without_a_program_and_keeps_the_controller_state_visible() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .with_context_setup(design::install)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), demo::demo_app());
    h.step();
    h.get_by_label("3D twin").click();
    h.step();
    h.step();
    h.get_by_label(demo::NOTICE);
    h.get_by_label("Axes not homed");
    h.get_by_label("Ø16").click();
    h.step();
    h.step();
    h.get_by_label("Reset view");
    h.get_by_label("Machine").click();
    h.step();
    h.step();
    assert_eq!(
        h.state().machine.view(),
        intuigui_app::machine::View::Machine
    );
}

/// No outside reference for where the notice goes: a regression test (issue #70). At the
/// demo's 1280 px it used to cover the end of the last tab.
#[test]
fn the_demo_notice_never_covers_a_tab() {
    for width in [1024.0, 1280.0, 1600.0] {
        let mut h = Harness::builder()
            .with_size(egui::vec2(width, 800.0))
            .with_context_setup(design::install)
            .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), demo::demo_app());
        h.step();
        h.step();
        let note = h.get_by_label(demo::NOTICE).rect();
        assert!(note.right() <= width, "{width}: {note:?}");
        for tab in ["Machine", "Program", "Messages", "3D twin"] {
            let r = h.get_by_label(tab).rect();
            assert!(!r.intersects(note), "{width}: {tab} {r:?} under {note:?}");
        }
    }
}
