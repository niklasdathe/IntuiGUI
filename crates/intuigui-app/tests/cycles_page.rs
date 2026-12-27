//! Turning, threading and drilling cycles from a form (roadmap step 6.1, issue #136), on the
//! stand-in lathe.
//!
//! What the cycles cut is compared with LinuxCNC's own in `src/cycles/make/tests.rs`; here it
//! is the way from an empty form to a program that ran.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/cycles-*.png`.

mod cycles_form;

use std::path::Path;
use std::time::{Duration, Instant};

use cycles_form::{H, TAKE, add, bar, choose, enter, left, pin, press, wait_for};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Command, MachineStatus, ProgramState};

/// The answer to the bar and the zero, asked before a program runs (issue #221).
const HELD: &str = "It is held like this and the zero is set";

const PANEL: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// The cycles page on a stand-in lathe that is on and homed.
fn page(c: MockConfig, size: egui::Vec2) -> H {
    page_in(None, c, size)
}

/// The same, with a folder for programs and saved lists.
fn page_in(dir: Option<&Path>, c: MockConfig, size: egui::Vec2) -> H {
    let mut gui = IntuiGui::new(Box::new(MockLathe::new(c)));
    if let Some(d) = dir {
        gui.machine.set_program_dir(d.to_path_buf());
    }
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        let sent = gui.machine.controller_mut().command(&cmd);
        sent.unwrap_or_else(|e| panic!("{e}"));
    }
    let mut h = Harness::builder()
        .with_size(size)
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    until(&mut h, 30, "homing", |s| s.homed.iter().all(|(_, x)| *x));
    press(&mut h, "Cycles");
    h
}

fn until(h: &mut H, seconds: u64, what: &str, is: impl Fn(&MachineStatus) -> bool) {
    let t0 = Instant::now();
    h.step();
    while !h.state().machine.status().is_some_and(&is) {
        assert!(t0.elapsed() < Duration::from_secs(seconds), "{what}");
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    h.step();
}

fn picture(h: &mut H, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_none() {
        return;
    }
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    let to = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
    img.save(to.join(format!("cycles-{name}.png")))
        .unwrap_or_else(|e| panic!("save: {e}"));
}

fn enabled(h: &H, label: &str) -> bool {
    !h.get_by_label(label).accesskit_node().is_disabled()
}

// Reference: ISO 965-1, the middle of the crest of M10-6g is 9.85 mm; the program's words are ISO 6983's and
// LinuxCNC's G76. Which steps there are and what the page says is our choice.
#[test]
fn a_threaded_pin_is_made_from_the_form_and_runs() {
    let mut h = page(MockConfig::modulathe_v2(), PANEL);
    h.get_by_label("Choose the material.");
    assert!(!enabled(&h, "Add a step"));
    bar(&mut h, "Carbon steel C45", "20", "60");
    wait_for(&mut h, "Add the first step.");
    picture(&mut h, "bar");

    press(&mut h, "Add a step");
    picture(&mut h, "add");
    press(&mut h, "Face");
    add(&mut h, "Turn");
    wait_for(&mut h, "type the diameter");
    enter(&mut h, "To Ø", "10");
    enter(&mut h, "Length", "30");
    wait_for(&mut h, TAKE);
    picture(&mut h, "turn");
    add(&mut h, "Chamfer");
    enter(&mut h, "Size", "1");
    add(&mut h, "Thread");
    choose(&mut h, "Thread", "M10-6g");
    enter(&mut h, "Length", "15");

    // the outside of the thread is thinner than its name says
    wait_for(&mut h, "The outside for M10-6g has to be Ø9.85 mm");
    assert!(h.query_by_label(TAKE).is_none());
    picture(&mut h, "fix");
    press(&mut h, "Make step 2 Ø9.85 mm");
    wait_for(&mut h, TAKE);

    add(&mut h, "Part off");
    enter(&mut h, "Part's length", "25");
    wait_for(&mut h, TAKE);
    h.get_by_label_contains("Set the zero 1 mm behind its end.");
    press(&mut h, "4  Thread");
    picture(&mut h, "thread");

    press(&mut h, TAKE);
    let program = h.state().machine.program_page().selected_program();
    let program = program
        .unwrap_or_else(|| panic!("no program"))
        .to_path_buf();
    let text = std::fs::read_to_string(&program).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        text.lines()
            .filter(|l| l.starts_with("G76 P1.5 Z-15."))
            .count(),
        1
    );
    assert!(program.with_file_name("cycles.intuijob").exists());
    h.get_by_label_contains("cycles.ngc");
    press(&mut h, HELD);
    assert!(enabled(&h, "Run program"));
    picture(&mut h, "program");
    press(&mut h, "Run program");
    until(&mut h, 20, "runs", |s| {
        s.program_state != ProgramState::Idle
    });
}

// Regression: our choice, no outside reference. The list keeps parting off last, a step can be
// moved and removed, and a number typed can be taken back.
#[test]
fn steps_are_moved_removed_and_their_numbers_changed() {
    let mut h = page(MockConfig::modulathe_v2(), PANEL);
    bar(&mut h, "Carbon steel C45", "20", "60");
    add(&mut h, "Part off");
    enter(&mut h, "Part's length", "20");
    add(&mut h, "Face");
    h.get_by_label("1  Face");
    press(&mut h, "2  Part off");
    press(&mut h, "Earlier");
    wait_for(&mut h, "The part is off already.");
    press(&mut h, "Later");
    wait_for(&mut h, TAKE);

    press(&mut h, "1  Face");
    enter(&mut h, "Depth of cut", "99");
    wait_for(&mut h, "The depth has to be between");
    press(&mut h, "Back to the suggested numbers");
    wait_for(&mut h, TAKE);
    press(&mut h, "Remove");
    h.get_by_label("1  Part off");
}

// Reference: IEC 60204-1 needs the stop within reach at all times; on the smallest panel
// supported (1280 x 720, issue #50) the way on must be on the page too.
#[test]
fn it_fits_the_small_panel() {
    let mut h = page(MockConfig::intui_lathe(), egui::vec2(1280.0, 720.0));
    bar(&mut h, "Carbon steel C45", "20", "60");
    add(&mut h, "Drill");
    enter(&mut h, "Depth to the tip", "25");
    wait_for(&mut h, TAKE);
    let r = h.get_by_label(TAKE).rect();
    assert!(r.max.y <= 720.0 && r.max.x <= 1280.0, "{r:?}");
    picture(&mut h, "small");
}

// Regression: the program that `program_run_live.rs` runs on LinuxCNC is the one this page
// makes. The words themselves are compared with LinuxCNC's cycles in
// `src/cycles/make/tests.rs`.
#[test]
fn the_page_makes_the_program_that_runs_on_linuxcnc() {
    let mut h = page(MockConfig::modulathe_v2(), PANEL);
    pin(&mut h);
    press(&mut h, TAKE);
    same_as_expected(&h, "pin");
}

#[test]
fn the_page_makes_the_left_hand_threads_that_run_on_linuxcnc() {
    let mut h = page(MockConfig::modulathe_v2(), PANEL);
    left(&mut h);
    picture(&mut h, "left-hand");
    press(&mut h, TAKE);
    same_as_expected(&h, "left");
}

// Regression test: that the page takes the Intui lathe's own tools, whose sizes it knows, for a
// retaining ring groove in a bored hole. The hole and the groove are checked in `make/tests.rs`.
#[test]
fn a_retaining_ring_groove_is_made_with_the_intui_tools() {
    let mut h = page(MockConfig::intui_lathe(), PANEL);
    choose(&mut h, "Tool set", "Intui");
    bar(&mut h, "Aluminium EN AW-6082", "30", "45");
    add(&mut h, "Drill");
    choose(&mut h, "Tool", "Drill 10.2");
    enter(&mut h, "Depth to the tip", "28");
    add(&mut h, "Bore");
    enter(&mut h, "To Ø", "16");
    enter(&mut h, "Depth", "20");
    wait_for(&mut h, TAKE);
    picture(&mut h, "bore-intui");
    add(&mut h, "Groove");
    press(&mut h, "Inside");
    enter(&mut h, "Floor Ø", "16.8");
    enter(&mut h, "Starts at", "10");
    enter(&mut h, "Width", "1.1");
    wait_for(&mut h, TAKE);
    assert!(h.query_by_label_contains("Try whether it goes").is_none());
    picture(&mut h, "ring-groove");
    press(&mut h, TAKE);
    let text = program(&h);
    assert!(text.contains("T7 ") && text.contains("T25 "), "{text}");
}

/// Compares the program on the program page with `tests/programs/cycles/NAME.ngc.expected`.
fn same_as_expected(h: &H, name: &str) {
    let to = Path::new(env!("CARGO_MANIFEST_DIR"));
    let to = to.join(format!("tests/programs/cycles/{name}.ngc.expected"));
    if std::env::var_os("INTUIGUI_WRITE_EXPECTED").is_some() {
        std::fs::write(&to, program(h)).unwrap_or_else(|e| panic!("{e}"));
    }
    let expected = std::fs::read_to_string(&to).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(program(h), expected);
}

/// An empty folder for programs.
fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("intuigui-cycles-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    dir
}

/// The text of the program on the program page.
fn program(h: &H) -> String {
    let page = h.state().machine.program_page();
    let p = page
        .selected_program()
        .unwrap_or_else(|| panic!("no program"));
    std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{e}"))
}

// Reference: issue #143, "a saved list opened again gives the same program, byte for byte, on
// the same lathe and tool table": the program before is the one expected after.
#[test]
fn a_list_outlives_a_restart_and_gives_the_same_program_again() {
    let dir = folder("kept");
    let start = |c| page_in(Some(&dir), c, PANEL);
    let mut h = start(MockConfig::modulathe_v2());
    pin(&mut h);
    press(&mut h, TAKE);
    let first = program(&h);
    // closed without saving, and there again
    drop(h);
    let mut h = start(MockConfig::modulathe_v2());
    wait_for(&mut h, TAKE);
    h.get_by_label("7  Part off");
    press(&mut h, TAKE);
    assert_eq!(program(&h), first);

    press(&mut h, "Cycles");
    press(&mut h, "Saved lists");
    h.get_by_label("No list is saved yet.");
    enter(&mut h, "Name", "Pin M10");
    press(&mut h, "Save the steps");
    h.get_by_label("Saved.");
    h.get_by_label("The same program as when \"Pin M10\" was saved.");

    // a change is not saved by itself, and never dropped without a question
    press(&mut h, "2  Turn");
    enter(&mut h, "Length", "14");
    wait_for(&mut h, TAKE);
    press(&mut h, "Saved lists");
    press(&mut h, "Start a new list");
    h.get_by_label("These steps are not saved.");
    press(&mut h, "Drop them");
    assert!(h.query_by_label("1  Face").is_none());
    wait_for(&mut h, "Add the first step.");

    press(&mut h, "Saved lists");
    h.key_press(egui::Key::Escape);
    h.step();
    press(&mut h, "Pin M10");
    picture(&mut h, "lists");
    press(&mut h, "Open");
    wait_for(&mut h, "The same program as when");
    picture(&mut h, "opened");
    press(&mut h, TAKE);
    assert_eq!(program(&h), first);
    drop(h);

    // on another lathe the page says so
    let mut h = start(MockConfig::intui_lathe());
    wait_for(&mut h, "Not the program that \"Pin M10\" was saved with");
    picture(&mut h, "other-lathe");
    h.get_by_label_contains("it was saved for the ModuLathe v2");

    press(&mut h, "Saved lists");
    press(&mut h, "Pin M10");
    press(&mut h, "Delete");
    press(&mut h, "Delete it");
    h.get_by_label("No list is saved yet.");
    h.get_by_label("1  Face");
    std::fs::remove_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
}

// Regression: our own format. A damaged file costs the list, never the page.
#[test]
fn a_damaged_list_is_reported() {
    let dir = folder("damaged");
    let lists = dir.join(".cycles");
    std::fs::create_dir_all(&lists).unwrap_or_else(|e| panic!("{e}"));
    for f in ["current.json", "half.cycles.json"] {
        std::fs::write(lists.join(f), "{\"format\": \"intuig").unwrap_or_else(|e| panic!("{e}"));
    }
    let mut h = page_in(Some(&dir), MockConfig::modulathe_v2(), PANEL);
    press(&mut h, "Saved lists");
    h.get_by_label_contains("The last list is lost");
    press(&mut h, "half");
    press(&mut h, "Open");
    h.get_by_label_contains("\"half\" cannot be opened");
    std::fs::remove_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
}
