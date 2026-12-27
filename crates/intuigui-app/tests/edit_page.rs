//! Changing a program on the program page with the pad (issue #200).
//!
//! Reference: `turn.ngc`, whose moves are LinuxCNC's (`rs274`, recorded for `backplot.rs`).
//! Three mistakes are put into a copy; once they are repaired on the page, the saved file is
//! that program again, byte for byte.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/program-edit*.png`.

use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Command, ProgramState};

/// The answer to the bar and the zero, asked before a program runs (issue #221).
const HELD: &str = "It is held like this and the zero is set";

type H = Harness<'static, IntuiGui>;

fn turn() -> String {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../intuigui-controller/tests/reference/conformance/turn.ngc");
    std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{e}"))
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

fn has(h: &H, label: &str) -> bool {
    h.query_by_label_contains(label).is_some()
}

fn enabled(h: &H, label: &str) -> bool {
    !h.get_by_label(label).accesskit_node().is_disabled()
}

fn page(name: &str, height: f32) -> (H, PathBuf) {
    let dir = std::env::temp_dir().join(format!("intuigui-edit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let lathe = MockLathe::new(MockConfig::modulathe_v2());
    let mut gui = IntuiGui::new(Box::new(lathe));
    gui.machine.set_expert(true);
    gui.machine.set_program_dir(dir.clone());
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        let c = gui.machine.controller_mut();
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, height))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    sleep(Duration::from_millis(600));
    h.step();
    press(&mut h, "Program");
    (h, dir)
}

fn shot(h: &mut H, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
        img.save(out.join(name)).unwrap_or_else(|e| panic!("{e}"));
    }
}

/// Taps line `n` in the list, which has to read `text`.
fn pick(h: &mut H, n: usize, text: &str) {
    let row = format!("{n:>5}   {text}");
    h.get_by_label(&row).scroll_to_me();
    for _ in 0..20 {
        h.step();
    }
    press(h, &row);
    h.get_by_label(&format!("Line {n}"));
}

/// Writes `text` into the line picked.
fn line(h: &mut H, n: usize, text: &str) {
    let label = format!("Line {n}");
    let field = |h: &H| {
        h.get_all_by_role(egui::accesskit::Role::TextInput)
            .next()
            .map(|f| f.rect().center())
            .unwrap_or_else(|| panic!("no field for {label}"))
    };
    let at = field(h);
    h.hover_at(at);
    h.drag_at(at);
    h.drop_at(at);
    h.step();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text(text.into()));
    h.step();
    h.key_press(egui::Key::Escape);
    h.step();
    h.step();
}

#[test]
fn a_program_is_repaired_on_the_page_and_saved_as_a_new_one() {
    let (mut h, dir) = page("repair", 800.0);
    let good = turn();
    let lines: Vec<&str> = good.lines().collect();
    // one line wrong, one missing, one too many
    let feed = lines
        .iter()
        .position(|l| l.starts_with("G1") && l.contains('Z'));
    let feed = feed.unwrap_or_else(|| panic!("no feed in Z"));
    let mut bad: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    bad[feed] = "G1 Z-600 F120".into();
    bad.remove(feed + 2);
    bad.insert(1, "G4 P9".into());
    let broken = bad.join("\n") + "\n";
    std::fs::write(dir.join("pin.ngc"), &broken).unwrap_or_else(|e| panic!("{e}"));
    sleep(Duration::from_millis(1100));
    h.step();
    h.step();
    press(&mut h, "pin.ngc");
    h.get_by_label_contains("Blocked: Check the zero point");

    press(&mut h, "Change");
    assert!(!enabled(&h, "Run program") && !enabled(&h, "Save as") && !enabled(&h, "Undo"));
    h.get_by_label("Save the program or close it first.");
    pick(&mut h, 2, "G4 P9");
    press(&mut h, "Delete line");
    let n = feed + 1;
    press(&mut h, "Undo");
    press(&mut h, "Delete line");
    pick(&mut h, n, "G1 Z-600 F120");
    line(&mut h, n, lines[feed]);
    // it is read again at once
    assert!(!has(&h, "Blocked:"));
    pick(&mut h, n + 1, lines[feed + 1]);
    press(&mut h, "New line");
    line(&mut h, n + 2, lines[feed + 2]);
    shot(&mut h, "program-edit.png");
    press(&mut h, "Save as");
    h.get_by_label_contains("The one it came from stays as it is.");
    shot(&mut h, "program-edit-name.png");
    press(&mut h, "Save");

    let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(read("pin_2.ngc"), good);
    assert_eq!(read("pin.ngc"), broken);
    // the new one is open and runs
    let page = h.state().machine.program_page();
    assert_eq!(page.picked(), Some(dir.join("pin_2.ngc")).as_deref());
    h.step();
    press(&mut h, HELD);
    press(&mut h, "Run program");
    let c = h.state_mut().machine.controller_mut();
    let s = c.status().unwrap_or_else(|e| panic!("{e}"));
    assert_ne!(s.program_state, ProgramState::Idle);
    let _ = std::fs::remove_dir_all(dir);
}

// Reference: the job file and program IntuiCAM's command line wrote. Its release is for that
// program only (SHA-256): a changed one is read back like any other, and a file that is there
// is never written over.
#[test]
fn a_released_program_loses_its_release() {
    let (mut h, dir) = page("released", 720.0);
    let jobs = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/jobs");
    for f in ["collar.ngc", "collar.intuijob"] {
        std::fs::copy(jobs.join(f), dir.join(f)).unwrap_or_else(|e| panic!("{e}"));
    }
    std::fs::write(dir.join("collar_2.ngc"), "M2\n").unwrap_or_else(|e| panic!("{e}"));
    sleep(Duration::from_millis(1100));
    h.step();
    h.step();
    press(&mut h, "collar.ngc");
    press(&mut h, "Change");
    assert!(!has(&h, "does not hold for a changed program"));
    pick(&mut h, 2, "(COLLAR_SHAFT)");
    press(&mut h, "Delete line");
    h.get_by_label_contains("does not hold for a changed program");
    assert!(has(&h, "Collisions are not checked") || has(&h, "read"));
    for label in ["Save as", "Discard", "Stop program"] {
        let r = h.get_by_label(label).rect();
        assert!(r.bottom() < 720.0, "{label} at {r:?}");
    }
    press(&mut h, "Save as");
    press(&mut h, "Save");
    h.get_by_label("There is already a collar_2.ngc. Take another name.");
    let other = std::fs::read_to_string(dir.join("collar_2.ngc"));
    assert_eq!(other.ok().as_deref(), Some("M2\n"));
    press(&mut h, "Back");
    // a tap on another file does not drop the changes
    press(&mut h, "collar_2.ngc");
    press(&mut h, "Discard");
    h.get_by_label_contains("Can run, but the part is not finished by it");
    let _ = std::fs::remove_dir_all(dir);
}
