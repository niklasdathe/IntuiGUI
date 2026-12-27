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
    h.get_by_label(demo::notice());
    h.get_by_label("Program").click();
    h.step();
    h.step();
    h.get_by_label(demo::notice());
    h.get_by_label("shaft.ngc").click();
    h.step();
    h.step();
    // its lines only for who asks for G-code (issue #222)
    let first = "; IntuiGUI browser demo: a stepped shaft from 30 mm bar.";
    assert!(h.query_by_label(first).is_none());
    h.state_mut().machine.set_expert(true);
    h.step();
    h.get_by_label(first);
    h.state_mut().machine.set_expert(false);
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
    h.get_by_label(demo::notice());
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
        let note = h.get_by_label(demo::notice()).rect();
        assert!(note.right() <= width, "{width}: {note:?}");
        if width >= 1280.0 {
            // beside the tabs, so that a 720 px high page keeps its room (issue #112)
            let tab = h.get_by_label("3D twin").rect();
            assert!(note.top() < tab.bottom(), "{width}: {note:?} under {tab:?}");
        }
        for tab in [
            "Machine", "Program", "Cycles", "Tools", "Messages", "3D twin",
        ] {
            let r = h.get_by_label(tab).rect();
            assert!(!r.intersects(note), "{width}: {tab} {r:?} under {note:?}");
        }
    }
}

fn press(h: &mut Harness<'static, IntuiGui>, label: &str) {
    h.get_by_label(label).click();
    for _ in 0..3 {
        h.step();
    }
}

fn status(h: &mut Harness<'static, IntuiGui>) -> intuigui_protocol::MachineStatus {
    let c = h.state_mut().machine.controller_mut();
    c.status().unwrap_or_else(|e| panic!("{e}"))
}

// Reference: IntuiCAM's CLI, byte for byte (`tests/programs/scans/SOURCE.md`): the demo makes
// the same change without a file system, and the mock controller, which only has what it was
// handed, opens and starts it (issue #95). Only the program's name differs, since IntuiCAM
// writes the scan's file name into it.
#[test]
fn a_scanned_part_can_be_changed_and_run_in_the_demo() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), demo::demo_app());
    h.step();
    for b in ["Reset emergency stop", "Switch on", "Home all axes"] {
        press(&mut h, b);
    }
    let t0 = std::time::Instant::now();
    while !status(&mut h).homed.iter().all(|(_, homed)| *homed) {
        assert!(t0.elapsed().as_secs() < 10, "homing timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
    press(&mut h, "Program");
    press(&mut h, demo::SCAN.0);
    let type_in = |h: &mut Harness<'static, IntuiGui>, field: &str, text: &str| {
        h.get_by_label(field).focus();
        h.step();
        h.get_by_label(field).type_text(text);
        h.step();
        h.step();
    };
    type_in(&mut h, "Front face to jaws", "50");
    type_in(&mut h, "In the jaws", "25");
    press(&mut h, "Solid");
    press(&mut h, "Material");
    press(&mut h, "Carbon steel C45 (1.0503), normalized");
    press(&mut h, "Held like this");
    let tap = |h: &mut Harness<'static, IntuiGui>, surface: &str| {
        h.get_by_label_contains(surface).click();
        h.step();
        h.step();
    };
    for (surface, size) in [("Diameter Ø20.0", "19.6"), ("Diameter Ø19.99", "19 h6")] {
        tap(&mut h, surface);
        type_in(&mut h, "New diameter", size);
        press(&mut h, "Change it");
    }
    tap(&mut h, "Diameter Ø20.0");
    press(&mut h, "Groove");
    type_in(&mut h, "From the front", "8");
    type_in(&mut h, "Width", "4");
    type_in(&mut h, "Down to Ø", "16");
    press(&mut h, "Cut this groove");
    // the page says that no real part was scanned: in the drawing, and in the program
    h.get_by_label(demo::notice());
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        img.save(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/web-demo-scan.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }
    let path = h.state().machine.program_page().selected_program();
    let path = path.unwrap_or_else(|| panic!("no program")).to_path_buf();
    assert!(path.starts_with("/demo") && !path.exists(), "{path:?}");
    press(&mut h, "Run program");
    let s = status(&mut h);
    assert_eq!(s.program, Some(path.display().to_string()));
    assert_ne!(s.program_state, ProgramState::Idle);

    // Reference: the comment IntuiCAM writes before the program stop; issue #110
    let t0 = std::time::Instant::now();
    while status(&mut h).program_state != ProgramState::Paused {
        assert!(t0.elapsed().as_secs() < 10, "no stop for the first tool");
        std::thread::sleep(Duration::from_millis(20));
    }
    h.step();
    h.step();
    let load = "LOAD T1 SCLCR1212-06 right, turning, facing, chamfering BY HAND, THEN CYCLE START";
    h.get_by_label(load);
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        let to = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/images/issues/110/program-stop.png");
        img.save(to).unwrap_or_else(|e| panic!("save: {e}"));
    }
    press(&mut h, "Continue");
    assert!(h.query_by_label(load).is_none());
}

// Reference: as for the demo programs above: the program IntuiCAM posts for the changed scan
// (`collar_shaft.ngc.expected`) runs to its end on the mock without an error. It stops at
// M00 for each tool change (LinuxCNC's documented program pause), and goes on when resumed.
#[test]
fn the_changed_scan_runs_to_its_end_on_the_mock() {
    let text = include_str!("programs/scans/collar_shaft.ngc.expected");
    let mut c = MockLathe::with_manual_clock(MockConfig::modulathe_v2());
    c.programs().add("/demo/changed.ngc", text);
    ok(&mut c, Command::ResetEmergencyStop);
    ok(&mut c, Command::PowerOn);
    ok(&mut c, Command::HomeAll);
    c.advance(Duration::from_secs(2));
    ok(&mut c, Command::SetMode(OperatingMode::Automatic));
    ok(&mut c, Command::OpenProgram("/demo/changed.ngc".into()));
    ok(&mut c, Command::Run { from_line: None });
    let mut state = ProgramState::Running;
    for _ in 0..20_000 {
        c.advance(Duration::from_millis(100));
        state = c.status().unwrap_or_else(|e| panic!("{e}")).program_state;
        match state {
            ProgramState::Idle => break,
            ProgramState::Paused => ok(&mut c, Command::Resume),
            ProgramState::Running => {}
        }
    }
    assert_eq!(state, ProgramState::Idle, "did not end");
    let errors: Vec<Event> = c
        .events()
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .filter(|e| matches!(e, Event::Error(_)))
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}
