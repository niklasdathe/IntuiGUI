//! Program folders and plain programs on the program page (roadmap 3.3, issue #148), on the
//! mock.
//!
//! Reference: `readback_live.rs` runs the same programs on LinuxCNC, which stops the ones
//! that are blocked here on the lines named here, and runs the others to their end.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/program-*.png`.

use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Command, MachineStatus, ProgramState};

/// The answer to the bar and the zero, asked before a program runs (issue #221).
const HELD: &str = "It is held like this and the zero is set";

type H = Harness<'static, IntuiGui>;

fn plain() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/plain")
}

/// More of what an operator writes (issue #151).
fn kinds() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/kinds")
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

fn enabled(h: &H, label: &str) -> bool {
    !h.get_by_label(label).accesskit_node().is_disabled()
}

fn state(h: &mut H) -> MachineStatus {
    let c = h.state_mut().machine.controller_mut();
    c.status().unwrap_or_else(|e| panic!("{e}"))
}

fn send(h: &mut H, commands: &[Command]) {
    for cmd in commands {
        let c = h.state_mut().machine.controller_mut();
        c.command(cmd).unwrap_or_else(|e| panic!("{e}"));
    }
}

fn page(dir: PathBuf, theme: egui::Theme) -> H {
    let mut gui = IntuiGui::new(Box::new(MockLathe::new(MockConfig::modulathe_v2())));
    gui.machine.set_expert(true);
    gui.machine.set_program_dir(dir);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(theme)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    press(&mut h, "Program");
    let on = [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ];
    send(&mut h, &on);
    for _ in 0..100 {
        sleep(Duration::from_millis(50));
        h.step();
        if state(&mut h).homed.iter().all(|(_, x)| *x) {
            break;
        }
    }
    h
}

fn shot(h: &mut H, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        h.step();
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
        img.save(out.join(name))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }
}

#[test]
fn a_program_the_machine_would_stop_does_not_start() {
    let mut h = page(plain(), egui::Theme::Light);
    press(&mut h, "past_x.ngc");
    let why = "Check the zero point: line 6 goes 133 mm past the upper X limit. That is with the zero point and tool offsets \
               as they are now.";
    h.get_by_label(&format!("Blocked: {why}"));
    assert!(!enabled(&h, "Run program") && !enabled(&h, "One line"));
    shot(&mut h, "program-blocked-limit.png");

    press(&mut h, "past_arc.ngc");
    h.get_by_label_contains(
        "Blocked: Check the zero point: line 5 goes 9.056 mm past the upper X limit",
    );
    press(&mut h, "no_tool.ngc");
    h.get_by_label("Blocked: Line 5 calls T77, which is not in the machine's tool table.");
    assert!(!enabled(&h, "Run program"));

    press(&mut h, "warnings.ngc");
    h.get_by_label("3 warnings: read them before you start");
    press(&mut h, HELD);
    assert!(enabled(&h, "Run program") && enabled(&h, "One line"));
    shot(&mut h, "program-warnings.png");

    press(&mut h, "fine.ngc");
    h.get_by_label("No problem found. Collisions are not checked.");
    press(&mut h, HELD);
    press(&mut h, "Run program");
    assert_eq!(state(&mut h).program_state, ProgramState::Running);
}

// Reference: closed form for the ways past the limit; that LinuxCNC stops these programs on
// the lines named and runs the others to their end is checked in `readback_live.rs`.
#[test]
fn subroutines_loops_inches_and_programs_without_modes_are_followed() {
    let mut h = page(kinds(), egui::Theme::Light);
    press(&mut h, "past_loop.ngc");
    h.get_by_label_contains(
        "Blocked: Check the zero point: line 5 goes 13 mm past the upper X limit",
    );
    press(&mut h, "past_inch.ngc");
    h.get_by_label_contains(
        "Blocked: Check the zero point: line 4 goes 9.2 mm past the upper X limit",
    );
    press(&mut h, "start_modes.ngc");
    h.get_by_label("No problem found. Collisions are not checked.");
    press(&mut h, "subroutine.ngc");
    h.get_by_label("No problem found. Collisions are not checked.");
    shot(&mut h, "program-subroutine.png");

    press(&mut h, "block_delete.ngc");
    h.get_by_label_contains("This program could not be checked. Line 4: ");
    press(&mut h, HELD);
    assert!(enabled(&h, "Run program"));
}

// Reference: closed form: with the zero point 118 mm further towards the chuck, Z-6 is Z-124
// on the machine, 4 mm past its limit of Z-120.
#[test]
fn a_moved_zero_point_is_seen_at_once() {
    use intuigui_protocol::{Axis, OperatingMode};
    let mut h = page(plain(), egui::Theme::Light);
    press(&mut h, "fine.ngc");
    press(&mut h, HELD);
    assert!(enabled(&h, "Run program"));
    let zero = [
        Command::SetMode(OperatingMode::ManualDataInput),
        Command::TouchOffWork {
            axis: Axis::Z,
            position: 118.0,
        },
    ];
    send(&mut h, &zero);
    h.step();
    h.step();
    h.get_by_label_contains(
        "Blocked: Check the zero point: line 7 goes 4 mm past the lower Z limit",
    );
    assert!(!enabled(&h, "Run program"));
}

// Reference: the file system: a file edited after it was picked is read again at the press.
#[test]
fn a_program_edited_after_it_was_picked_is_read_again() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("readback_edited");
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let text = std::fs::read_to_string(plain().join("fine.ngc")).unwrap_or_default();
    let write = |t: &str| {
        std::fs::write(dir.join("fine.ngc"), t).unwrap_or_else(|e| panic!("{e}"));
    };
    write(&text);
    let mut h = page(dir.clone(), egui::Theme::Light);
    press(&mut h, "fine.ngc");
    press(&mut h, HELD);
    assert!(enabled(&h, "Run program"));
    write(&text.replacen("Z-6", "Z-600", 1));
    press(&mut h, "Run program");
    assert_eq!(state(&mut h).program_state, ProgramState::Idle);
    h.get_by_label_contains(
        "Blocked: Check the zero point: line 7 goes 480 mm past the lower Z limit",
    );
}

// Reference: the file system; the operator's way through it as in the issue: into a folder and
// back, never above the program folder, and a new file without a press.
#[test]
fn browse_the_program_folder() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("Programs");
    let _ = std::fs::remove_dir_all(&root);
    for d in ["Bushings", "Shafts/Motor shafts"] {
        std::fs::create_dir_all(root.join(d)).unwrap_or_else(|e| panic!("{e}"));
    }
    let copy = |from: &str, to: &str| {
        std::fs::copy(plain().join(from), root.join(to)).unwrap_or_else(|e| panic!("{e}"));
    };
    copy("fine.ngc", "pin.ngc");
    copy("warnings.ngc", "sleeve.ngc");
    copy("fine.ngc", "Shafts/shaft_24.ngc");
    copy("past_x.ngc", "Shafts/spacer.ngc");
    copy("fine.ngc", "Shafts/Motor shafts/nema23.ngc");

    let mut h = page(root.clone(), egui::Theme::Light);
    h.get_by_label("Folder: Programs");
    assert!(h.query_by_label_contains("Back to").is_none());
    press(&mut h, "Shafts");
    h.get_by_label("Folder: Programs  ›  Shafts");
    press(&mut h, "shaft_24.ngc");
    h.get_by_label("shaft_24.ngc  ·  under a minute  ·  11 lines");
    shot(&mut h, "program-folders.png");

    press(&mut h, "Motor shafts");
    h.get_by_label("nema23.ngc");
    // the program picked before stays picked
    h.get_by_label("shaft_24.ngc  ·  under a minute  ·  11 lines");
    press(&mut h, "Back to Shafts");
    press(&mut h, "Back to Programs");
    assert!(h.query_by_label_contains("Back to").is_none());

    press(&mut h, "Newest first");
    sleep(Duration::from_millis(1100));
    copy("fine.ngc", "zapfen.ngc");
    h.step();
    h.step();
    let top = |h: &H, l: &str| h.get_by_label(l).rect().top();
    assert!(top(&h, "zapfen.ngc") < top(&h, "pin.ngc"));
    press(&mut h, "By name");
    assert!(top(&h, "zapfen.ngc") > top(&h, "pin.ngc"));

    press(&mut h, "Bushings");
    h.get_by_label("No programs in this folder.");
}

fn type_into(h: &mut H, label: &str, value: &str) {
    h.get_by_label(label).focus();
    h.step();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.step();
    h.get_by_label(label).type_text(value);
    h.step();
    h.key_press(egui::Key::Escape);
    for _ in 0..3 {
        h.step();
    }
}

// Reference: closed form on the program's own numbers: a bar of 30 mm that stands 25 mm out
// has its jaws at Z -25, 5 mm short of the first cut's Z -30. Line 12 goes to Z -30 at X 24 at
// rapid (the G0 of line 9 is still in force: LinuxCNC G-code reference, "Modal Groups"), where
// the first cut left 27 mm. What is not given is not checked, and the page says so.
#[test]
fn a_rapid_into_the_bar_or_the_jaws_is_named() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/crash");
    let mut h = page(dir, egui::Theme::Light);
    press(&mut h, "pin.ngc");
    h.get_by_label("No problem found. Collisions are not checked.");
    type_into(&mut h, "Bar Ø", "30");
    h.get_by_label("No problem found. Collisions are not checked.");
    type_into(&mut h, "Stands out of the jaws", "25");
    h.get_by_label("Blocked: Line 8 takes the tool 5 mm behind the front of the jaws.");
    type_into(&mut h, "Stands out of the jaws", "40");
    h.get_by_label("Blocked: Line 12 goes into the bar at rapid, near X 24 Z 0.");
    shot(&mut h, "program-crash.png");
    press(&mut h, HELD);
    assert!(!enabled(&h, "Run program") && !enabled(&h, "One line"));
    // the sizes stay in view, for one of them may be what is wrong
    type_into(&mut h, "Bar Ø", "24");
    h.get_by_label("No problem found with the bar and the jaws.");
    assert!(enabled(&h, "Run program"));
}

// Reference: closed form: with the jaws at Z -40 the tip stops 4 mm in front of them, and half
// the 11.9 mm shank of the neutral tool (ISO 5608 style N, the mock's T3 is IntuiCAM's
// SDNCN1212) stands 1.95 mm behind their front, seen from the nose centre 1.55 mm.
#[test]
fn a_holder_that_reaches_the_jaws_is_named() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/crash");
    let mut h = page(dir, egui::Theme::Light);
    press(&mut h, "holder.ngc");
    type_into(&mut h, "Bar Ø", "30");
    type_into(&mut h, "Stands out of the jaws", "40");
    h.get_by_label_contains("Blocked: Line 8: the holder of T3 reaches 1.");
    shot(&mut h, "program-holder.png");
    press(&mut h, HELD);
    assert!(!enabled(&h, "Run program"));
    type_into(&mut h, "Stands out of the jaws", "45");
    h.get_by_label("No problem found with the bar and the jaws.");
    assert!(enabled(&h, "Run program"));
}
