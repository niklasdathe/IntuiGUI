//! An existing part changed on the program page (roadmap backlog 8, issue #67): pick its
//! scan, say how it is held, tap surfaces, change them, run.
//!
//! References:
//! - the simulated part's true diameters (`tests/programs/scans/SOURCE.md`), which the
//!   scanner simulation started from;
//! - IntuiCAM's own CLI at the pinned commit: the page's program must equal the one the
//!   CLI posts for the same changes, byte for byte.
//!
//! The scan is simulated and the controller is the mock. With `INTUIGUI_SCREENSHOTS=1` it
//! also writes `docs/images/scan-*.png`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::scan::{Cut, CutEnd};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_controller::Controller;
use intuigui_protocol::{Axis, Command, OperatingMode, ProgramState};

/// The simulated scan.
const SCAN: &str = "collar_shaft.json";

type H = Harness<'static, IntuiGui>;

fn scans() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/scans")
}

/// A folder of its own with the test scan: the page saves changes beside the scan.
fn folder() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir()
        .join(format!("intuigui-scan-page-{}-{n}", std::process::id()))
        .join("scans");
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::copy(scans().join(SCAN), dir.join(SCAN)))
        .unwrap_or_else(|e| panic!("{e}"));
    dir
}

fn page_sized(height: f32) -> H {
    let h = open(&folder(), height);
    h.get_by_label("Say how the part is held.");
    h
}

/// The page with the scan in `dir` picked, on a machine that is on and homed.
fn open(dir: &Path, height: f32) -> H {
    let mut lathe = MockLathe::new(MockConfig::modulathe_v2());
    for c in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        lathe.command(&c).unwrap_or_else(|e| panic!("{e}"));
    }
    let mut gui = IntuiGui::new(Box::new(lathe));
    gui.machine.set_program_dir(dir.to_path_buf());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, height))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    press(&mut h, "Program");
    press(&mut h, SCAN);
    // the mock takes real time to home
    let t0 = std::time::Instant::now();
    while h.query_by_label("Home the machine first.").is_some() {
        assert!(t0.elapsed().as_secs() < 10, "homing timed out");
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.step();
    }
    h
}

fn page() -> H {
    page_sized(800.0)
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    // down, up, the new step, and the drawing giving way to it
    for _ in 0..4 {
        h.step();
    }
}

/// Taps the surface whose name starts with `name`.
fn tap(h: &mut H, name: &str) {
    h.get_by_label_contains(name).click();
    h.step();
    h.step();
}

fn enter(h: &mut H, label: &str, value: &str) {
    h.get_by_label(label).focus();
    h.step();
    h.get_by_label(label).type_text(value);
    h.step();
    h.step();
}

/// Chooses the material whose name starts with `name`.
fn material(h: &mut H, name: &str) {
    press(h, "Material");
    h.get_by_label_contains(name).scroll_to_me();
    for _ in 0..4 {
        h.step();
    }
    h.get_by_label_contains(name).click();
    h.step();
    h.step();
    h.step();
}

/// Empties a field.
fn clear(h: &mut H, label: &str) {
    h.get_by_label(label).focus();
    h.step();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.step();
    h.key_press(egui::Key::Backspace);
    h.step();
}

fn hold(h: &mut H) {
    enter(h, "Front face to jaws", "50");
    enter(h, "In the jaws", "25");
    press(h, "Solid");
    material(h, "Carbon steel C45");
    press(h, "Held like this");
}

/// Asserts that every control named in `labels` lies inside the card, unscrolled: above
/// the choice of screen at the foot of the page and the margins between.
fn in_view(h: &H, step: &str, labels: &[&str]) {
    let foot = h.get_by_label("Screen").rect().center().y
        - design::TOUCH_MIN / 2.0
        - design::space::S
        - design::space::M;
    for label in labels {
        let r = h.get_by_label(label).rect();
        assert!(
            r.top() >= 0.0 && r.bottom() <= foot,
            "{step}: {label} lies at y {}..{}, the page ends at {foot}",
            r.top(),
            r.bottom()
        );
    }
}

fn shot(h: &mut H, file: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_none() {
        return;
    }
    h.step();
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    img.save(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/images")
            .join(file),
    )
    .unwrap_or_else(|e| panic!("save: {e}"));
}

// Reference: the true diameters the simulated scan started from; each measured one agrees
// within the expanded uncertainty (k = 2) the page states.
#[test]
fn the_page_shows_the_true_sizes() {
    let h = page();
    let part = h
        .state()
        .machine
        .program_page()
        .scan()
        .unwrap_or_else(|| panic!("no scan"))
        .part();
    let measured: Vec<_> = part.features.iter().filter_map(|f| f.measured).collect();
    let truth = [20.012, 16.970, 19.993, 30.000];
    assert_eq!(measured.len(), truth.len());
    for (m, t) in measured.iter().zip(truth) {
        assert!(
            (m.diameter_mm - t).abs() <= m.uncertainty_mm,
            "{} against {t}",
            m.diameter_mm
        );
    }
}

// Reference: IntuiCAM's CLI (`tests/programs/scans/SOURCE.md`), byte for byte.
#[test]
fn changes_on_the_screen_give_the_program_intuicam_posts() {
    changes_give_the_program(page(), false);
}

// Reference: the same program, on the smallest screen the roadmap targets, a 1280 × 720
// panel (720p, ITU-R BT.1543 / SMPTE 296M frame).
#[test]
fn the_same_changes_can_be_made_on_a_720p_panel() {
    changes_give_the_program(page_sized(720.0), true);
}

fn changes_give_the_program(mut h: H, small: bool) {
    let shot = |h: &mut H, file: &str| match (small, file) {
        (false, _) => shot(h, file),
        (true, "scan-changed.png") => shot(h, "issues/90/changed.png"),
        _ => {}
    };
    h.get_by_label("Say how the part is held.");
    shot(&mut h, "scan-held.png");
    hold(&mut h);
    h.get_by_label("Change a surface of the part.");

    tap(&mut h, "Diameter Ø20.0");
    shot(&mut h, "scan-tap.png");
    enter(&mut h, "New diameter", "19.6");
    press(&mut h, "Change it");
    tap(&mut h, "Diameter Ø19.99");
    enter(&mut h, "New diameter", "19 h6");
    press(&mut h, "Change it");
    tap(&mut h, "Diameter Ø20.0");
    press(&mut h, "Groove");
    enter(&mut h, "From the front", "8");
    enter(&mut h, "Width", "4");
    enter(&mut h, "Down to Ø", "16");
    press(&mut h, "Cut this groove");
    shot(&mut h, "scan-changed.png");

    let program = |h: &H| {
        let dir = std::env::temp_dir().join("intuigui-scans");
        let s = h.state().machine.program_page().selected_program();
        let p = s.unwrap_or_else(|| panic!("no program"));
        assert!(p.starts_with(&dir));
        (
            p.to_path_buf(),
            std::fs::read_to_string(p).unwrap_or_default(),
        )
    };
    let want = std::fs::read_to_string(scans().join("collar_shaft.ngc.expected"))
        .unwrap_or_else(|e| panic!("{e}"));
    let (all, text) = program(&h);
    assert_eq!(text, want, "not the program IntuiCAM posts");
    press(&mut h, "Toolpath");
    shot(&mut h, "scan-toolpath.png");
    press(&mut h, "Part");

    // picking the scan again keeps the changes
    press(&mut h, "collar_shaft.json");
    assert_eq!(program(&h).1, want);

    // taking a change back gives another program under another name, so the controller
    // cannot be left with the old one
    h.get_all_by_label_contains("Undo Groove")
        .next()
        .unwrap_or_else(|| panic!("no undo"))
        .click();
    h.step();
    h.step();
    let (fewer, text) = program(&h);
    assert_ne!(fewer, all);
    assert_ne!(text, want);
}

// Reference: closed form: turning only removes material, so a diameter above the measured
// one cannot be made. The change is refused, the part stays as it was, nothing can run.
#[test]
fn a_larger_diameter_is_refused_with_the_reason() {
    let mut h = page();
    hold(&mut h);
    tap(&mut h, "Diameter Ø20.0");
    enter(&mut h, "New diameter", "21");
    press(&mut h, "Change it");
    h.get_by_label_contains("turning only removes material");
    shot(&mut h, "scan-refused.png");
    let page = h.state().machine.program_page();
    assert!(page.scan().is_some_and(|s| s.edits().is_empty()));
    assert!(page.selected_program().is_none());
    h.get_by_label("Change a surface of the part.");
}

// Reference: ISO 9241-110:2020 "controllability" (every control the task needs must be
// reachable; clause number **unverified**) on a 1280 × 720 panel (issue #90).
#[test]
fn every_step_fits_a_720p_panel_without_scrolling() {
    let mut h = page_sized(720.0);
    let holding = [
        "Front face to jaws",
        "In the jaws",
        "Solid",
        "Hollow",
        "Material",
        "Held like this",
    ];
    in_view(&h, "holding", &holding);
    shot(&mut h, "issues/90/after.png");
    press(&mut h, "Hollow");
    in_view(&h, "hollow", &holding);
    in_view(&h, "hollow", &["Bore Ø", "Depth"]);
    hold(&mut h);
    in_view(&h, "held", &["Change holding or material"]);
    let size = ["New diameter", "Change it", "Groove", "Edge"];
    let groove = [
        "From the front",
        "Width",
        "Down to Ø",
        "Cut this groove",
        "Back",
    ];
    // without a program, then with one, whose Part and Toolpath buttons take room
    for (new, name) in [("19.6", "first"), ("19.5", "second")] {
        tap(&mut h, "Diameter Ø20.0");
        in_view(&h, name, &size);
        press(&mut h, "Groove");
        in_view(&h, name, &groove);
        press(&mut h, "Back");
        clear(&mut h, "New diameter");
        enter(&mut h, "New diameter", "21");
        press(&mut h, "Change it");
        h.get_by_label_contains("turning only removes material");
        h.step();
        in_view(&h, name, &size);
        if name == "second" {
            shot(&mut h, "issues/90/refused.png");
        }
        clear(&mut h, "New diameter");
        enter(&mut h, "New diameter", new);
        press(&mut h, "Change it");
        in_view(&h, name, &["Change holding or material"]);
    }
}

// Reference: IntuiCAM's planner, called directly with the material's data (VDI 3323 group
// and its cutting speeds): the page must hand on the material that was chosen, and none
// before (issue #93).
#[test]
fn the_material_is_asked_for_and_the_program_is_for_it() {
    use intuicam_project::hollow::Inside;
    use intuicam_project::rework::{self, Clamping, Edit};
    let mut h = page();
    enter(&mut h, "Front face to jaws", "50");
    enter(&mut h, "In the jaws", "25");
    // nothing is assumed: the step does not end without the inside and a material, and the
    // page says why
    press(&mut h, "Held like this");
    h.get_by_label("Say whether the part is hollow.");
    press(&mut h, "Solid");
    press(&mut h, "Held like this");
    h.get_by_label("Choose the material.");
    shot(&mut h, "issues/93/ask.png");
    press(&mut h, "Material");
    shot(&mut h, "issues/93/choose.png");
    h.key_press(egui::Key::Escape);
    h.step();
    // however long its name, the step stays beside the run controls
    material(&mut h, "Carbon steel C45");
    let done = h.get_by_label("Held like this").rect();
    let run = h.get_by_label("Run program").rect();
    assert!(done.right() < run.left(), "{done:?} reaches {run:?}");
    shot(&mut h, "issues/93/long-name.png");
    material(&mut h, "Aluminium EN AW-6082");
    press(&mut h, "Held like this");
    h.get_by_label_contains("Aluminium EN AW-6082");
    tap(&mut h, "Diameter Ø20.0");
    enter(&mut h, "New diameter", "19.6");
    press(&mut h, "Change it");
    h.get_by_label_contains("Aluminium EN AW-6082");
    shot(&mut h, "issues/93/shown.png");

    let page = h.state().machine.program_page();
    let part = page.scan().unwrap_or_else(|| panic!("no scan")).part();
    let posted = |id: &str| {
        let mut settings = intuicam_project::Settings::default();
        settings.post.program_name = "COLLAR_SHAFT_REWORK".into();
        settings.material = intuicam_tooling::builtin_materials()
            .into_iter()
            .find(|m| m.id == id)
            .unwrap_or_else(|| panic!("no {id}"));
        let held = Clamping {
            chuck_face_z: -50.0,
            gripped_mm: 25.0,
        };
        // the Ø20.012 surface: number 2 in the CLI call in SOURCE.md, which counts from 1
        let edits = [Edit::Diameter {
            feature: 1,
            diameter: 19.6,
        }];
        rework::plan(&settings, part, held, &Inside::Solid, &edits)
            .unwrap_or_else(|e| panic!("{e}"))
            .post(&settings)
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .text
    };
    let made = page
        .selected_program()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    assert_eq!(made, posted("en-aw-6082"));
    assert_ne!(made, posted("c45"), "the material makes no difference");
}

/// Fills in a field with the pad's keys only: a tap on the field, then the keys.
fn key_in(h: &mut H, field: &str, keys: &[&str]) {
    press(h, field);
    for k in keys {
        key(h, k);
    }
    press(h, "Done");
    assert!(h.query_by_label("Done").is_none(), "the pad stays open");
}

// Reference: IntuiCAM's CLI, byte for byte as above, with no keyboard: every number comes
// from the pad (issue #92). The page is a 1280 × 720 panel.
#[test]
fn the_whole_change_works_without_a_keyboard() {
    let mut h = page_sized(720.0);
    key_in(&mut h, "Front face to jaws", &["5", "0"]);
    key_in(&mut h, "In the jaws", &["2", "5"]);
    press(&mut h, "Solid");
    material(&mut h, "Carbon steel C45");
    press(&mut h, "Held like this");
    tap(&mut h, "Diameter Ø20.0");
    press(&mut h, "New diameter");
    press(&mut h, "Largest: Ø19.999");
    // the pad covers neither its field nor the buttons that stop the machine
    let pad = h
        .get_by_label("Clear")
        .rect()
        .union(h.get_by_label("Largest: Ø19.999").rect());
    for label in ["New diameter", "Change it", "Run program", "Stop program"] {
        let r = h.get_by_label(label).rect();
        assert!(
            !pad.expand(design::space::M).intersects(r),
            "the pad covers {label}"
        );
    }
    press(&mut h, "Clear");
    for k in ["1", "9", ".", "6"] {
        key(&mut h, k);
    }
    shot(&mut h, "issues/92/size.png");
    press(&mut h, "Done");
    press(&mut h, "Change it");
    tap(&mut h, "Diameter Ø19.99");
    key_in(&mut h, "New diameter", &["1", "9", "h6"]);
    press(&mut h, "Change it");
    tap(&mut h, "Diameter Ø20.0");
    press(&mut h, "Groove");
    key_in(&mut h, "From the front", &["8"]);
    key_in(&mut h, "Width", &["4"]);
    key_in(&mut h, "Down to Ø", &["1", "7", "Delete", "6"]);
    press(&mut h, "Cut this groove");
    let made = h.state().machine.program_page().selected_program();
    let made = made.and_then(|p| std::fs::read_to_string(p).ok());
    let want = std::fs::read_to_string(scans().join("collar_shaft.ngc.expected")).ok();
    assert!(want.is_some());
    assert_eq!(made, want);
}

/// Presses a key of the pad: a single character, or a key with a name.
fn key(h: &mut H, k: &str) {
    let name = if k.len() == 1 {
        format!("Key {k}")
    } else {
        k.to_string()
    };
    press(h, &name);
}

/// The three changes of the CLI call in SOURCE.md.
fn change_all(h: &mut H) {
    hold(h);
    for (surface, size) in [("Diameter Ø20.0", "19.6"), ("Diameter Ø19.99", "19 h6")] {
        tap(h, surface);
        enter(h, "New diameter", size);
        press(h, "Change it");
    }
    tap(h, "Diameter Ø20.0");
    press(h, "Groove");
    enter(h, "From the front", "8");
    enter(h, "Width", "4");
    enter(h, "Down to Ø", "16");
    press(h, "Cut this groove");
}

// Reference: IntuiCAM's CLI, byte for byte: the program made after a restart is the one
// posted for the same changes (issue #91).
#[test]
fn changes_are_there_after_a_restart() {
    let dir = folder();
    let mut h = open(&dir, 720.0);
    change_all(&mut h);
    drop(h);

    let mut h = open(&dir, 720.0);
    // only the scan is listed, not the file beside it
    assert!(h.query_by_label_contains("changes.json").is_none());
    // offered, not applied: the part may be held differently by now
    h.get_by_label("Go on or start again.");
    assert!(
        h.state()
            .machine
            .program_page()
            .selected_program()
            .is_none()
    );
    in_view(&h, "saved", &["Go on with these", "Start again"]);
    shot(&mut h, "issues/91/offered.png");
    press(&mut h, "Go on with these");
    shot(&mut h, "issues/91/back.png");
    let page = h.state().machine.program_page();
    let made = page
        .selected_program()
        .and_then(|p| std::fs::read_to_string(p).ok());
    let want = std::fs::read_to_string(scans().join("collar_shaft.ngc.expected")).ok();
    assert!(want.is_some());
    assert_eq!(made, want);
    assert_eq!(
        page.scan().and_then(|s| s.material()),
        Some("Carbon steel C45 (1.0503), normalized")
    );
}

// Reference: FIPS 180-4 (SHA-256): any other file content has another digest, so changes
// are never put on another scan. No outside reference for the wording: a regression test.
#[test]
fn saved_changes_are_not_put_on_another_scan() {
    let dir = folder();
    let mut h = open(&dir, 800.0);
    hold(&mut h);
    tap(&mut h, "Diameter Ø20.0");
    enter(&mut h, "New diameter", "19.6");
    press(&mut h, "Change it");
    drop(h);

    // starting again asks for everything anew
    let mut h = open(&dir, 800.0);
    press(&mut h, "Start again");
    h.get_by_label("Say how the part is held.");
    drop(h);

    // a new scan of the same name
    let scan = std::fs::read_to_string(dir.join(SCAN)).unwrap_or_default();
    std::fs::write(dir.join(SCAN), scan + "\n").unwrap_or_else(|e| panic!("{e}"));
    let mut h = open(&dir, 800.0);
    h.get_by_label("Say how the part is held.");
    h.get_by_label_contains("The part was scanned again.");
    shot(&mut h, "issues/91/other-scan.png");
    drop(h);

    // a damaged file is said to be one, and does no harm
    let saved = dir.join("collar_shaft.changes.json");
    assert!(saved.is_file());
    std::fs::write(&saved, "{").unwrap_or_else(|e| panic!("{e}"));
    let h = open(&dir, 800.0);
    h.get_by_label("Say how the part is held.");
    h.get_by_label_contains("The saved changes cannot be read");
}

/// The program on the page.
fn made(h: &H) -> Option<String> {
    let page = h.state().machine.program_page();
    std::fs::read_to_string(page.selected_program()?).ok()
}

// Reference: IntuiCAM's CLI, byte for byte (`tests/programs/scans/SOURCE.md`): a hollow part
// with a chamfer, a radius and a cleaned shoulder, made on a 1280 × 720 panel (issue #105).
#[test]
fn a_hollow_part_gets_edges_and_a_clean_shoulder() {
    let dir = folder();
    let mut h = open(&dir, 720.0);
    enter(&mut h, "Front face to jaws", "50");
    enter(&mut h, "In the jaws", "25");
    material(&mut h, "Carbon steel C45");
    press(&mut h, "Hollow");
    press(&mut h, "Held like this");
    h.get_by_label("Say how wide the bore is.");
    enter(&mut h, "Bore Ø", "10");
    shot(&mut h, "issues/105/hollow.png");
    press(&mut h, "Held like this");

    tap(&mut h, "Diameter Ø20.0");
    enter(&mut h, "New diameter", "19.6");
    press(&mut h, "Change it");
    tap(&mut h, "Diameter Ø29.99");
    let more = ["Groove", "Edge", "Thread", "Shoulder"];
    in_view(&h, "a shoulder", &more);
    press(&mut h, "Edge");
    let edge = [
        "Front edge",
        "Back edge",
        "Chamfer 45°",
        "Radius",
        "Size",
        "Cut this edge",
        "Back",
    ];
    in_view(&h, "an edge", &edge);
    enter(&mut h, "Size", "1");
    shot(&mut h, "issues/105/edge.png");
    press(&mut h, "Cut this edge");
    tap(&mut h, "Diameter Ø20.0");
    press(&mut h, "Edge");
    press(&mut h, "Radius");
    enter(&mut h, "Size", "1.5");
    press(&mut h, "Cut this edge");
    tap(&mut h, "Diameter Ø29.99");
    press(&mut h, "Shoulder");
    enter(&mut h, "Take off", "0.1");
    in_view(
        &h,
        "the shoulder",
        &["Take off", "Cut the shoulder", "Back"],
    );
    press(&mut h, "Cut the shoulder");
    // Reference: closed form: a radius of 1.5 on Ø19.6 leaves Ø16.6 at the front face, so
    // (16.6 - 10) / 2 = 3.30 mm over the bore
    h.get_by_label_contains("The thinnest wall is 3.30 mm.");
    shot(&mut h, "issues/105/changed.png");
    let want = std::fs::read_to_string(scans().join("hollow_shaft.ngc.expected"))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(made(&h).as_deref(), Some(want.as_str()));

    // a size for the same edge takes the place of the earlier one
    tap(&mut h, "Diameter Ø29.99");
    press(&mut h, "Edge");
    enter(&mut h, "Size", "0.8");
    press(&mut h, "Cut this edge");
    let edits = |h: &H| {
        let page = h.state().machine.program_page();
        page.scan().map(|s| s.edits().to_vec()).unwrap_or_default()
    };
    assert_eq!(edits(&h).len(), 4);
    let last = made(&h);
    let kept = edits(&h);
    drop(h);

    // and the bore is among what is saved
    let mut h = open(&dir, 720.0);
    press(&mut h, "Go on with these");
    assert_eq!(edits(&h), kept);
    assert!(last.is_some());
    assert_eq!(made(&h), last);
}

// Reference: IntuiCAM's CLI, byte for byte (`tests/programs/scans/SOURCE.md`): a part with a
// bore in two steps from the front and one from the back, on a 1280 × 720 panel (issue #204).
#[test]
fn a_bore_in_steps_from_both_ends() {
    let dir = folder();
    let mut h = open(&dir, 720.0);
    enter(&mut h, "Front face to jaws", "50");
    enter(&mut h, "In the jaws", "25");
    material(&mut h, "Carbon steel C45");
    press(&mut h, "Hollow");
    enter(&mut h, "Bore Ø", "12");
    enter(&mut h, "Depth", "20");
    press(&mut h, "Another bore");
    enter(&mut h, "Bore Ø", "8");
    enter(&mut h, "Depth", "40");
    press(&mut h, "Another bore");
    press(&mut h, "From the back");
    h.get_by_label("The depth counts from the back end, 75 mm behind the front.");
    enter(&mut h, "Bore Ø", "16");
    enter(&mut h, "Depth", "15");
    let row = [
        "Bore 1",
        "Bore 2",
        "Bore 3",
        "From the back",
        "Remove",
        "Material",
        "Held like this",
    ];
    in_view(&h, "the steps", &row);
    let card = h.get_by_label("Held like this").rect().right();
    let last = h.get_by_label("Remove").rect().right();
    assert!(
        last <= card + 20.0,
        "the row ends at {last}, the one below at {card}"
    );
    shot(&mut h, "issues/204/steps.png");
    press(&mut h, "Held like this");
    tap(&mut h, "Diameter Ø20.0");
    enter(&mut h, "New diameter", "19.6");
    press(&mut h, "Change it");
    let want = std::fs::read_to_string(scans().join("stepped_shaft.ngc.expected"))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(made(&h).as_deref(), Some(want.as_str()));
    drop(h);

    // and the steps are among what is saved
    let mut h = open(&dir, 720.0);
    press(&mut h, "Go on with these");
    assert_eq!(made(&h).as_deref(), Some(want.as_str()));
}

// Reference: closed form: a shoulder that is `l` from the front face and shall be `n` from it
// moves by `n - l` (issue #204).
#[test]
fn a_shoulder_moves_to_a_typed_length() {
    let mut h = open(&folder(), 720.0);
    hold(&mut h);
    tap(&mut h, "Diameter Ø29.99");
    press(&mut h, "Shoulder");
    enter(&mut h, "Take off", "0.1");
    enter(&mut h, "or length from the front", "30.5");
    in_view(
        &h,
        "the shoulder",
        &["Take off", "Cut the shoulder", "Back"],
    );
    shot(&mut h, "issues/204/length.png");
    press(&mut h, "Cut the shoulder");
    let page = h.state().machine.program_page();
    let scan = page.scan().unwrap_or_else(|| panic!("no scan"));
    let [intuicam_project::rework::Edit::Shoulder { feature, depth }] = scan.edits() else {
        panic!("{:?}", scan.edits());
    };
    let was = -scan.part().features[*feature].z_front;
    assert!((was + depth - 30.5).abs() < 1e-9, "{was} {depth}");
    assert!(made(&h).is_some());
}

// Reference: the file IntuiGUI wrote before it asked for the inside (issue #91): the same,
// without the entry `inside`. Its changes are kept, and the page asks for what is missing.
#[test]
fn changes_saved_before_the_page_asked_for_a_bore_still_open() {
    let dir = folder();
    let mut h = open(&dir, 720.0);
    change_all(&mut h);
    drop(h);
    let file = dir.join("collar_shaft.changes.json");
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let mut json: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}"));
    let inside = json.as_object_mut().and_then(|o| o.remove("inside"));
    assert_eq!(inside, Some("solid".into()));
    std::fs::write(&file, json.to_string()).unwrap_or_else(|e| panic!("{e}"));

    let mut h = open(&dir, 720.0);
    press(&mut h, "Go on with these");
    h.get_by_label_contains("Please also say whether");
    assert!(made(&h).is_none());
    press(&mut h, "Solid");
    press(&mut h, "Held like this");
    let want = std::fs::read_to_string(scans().join("collar_shaft.ngc.expected")).ok();
    assert!(want.is_some());
    assert_eq!(made(&h), want);
}

// Reference: closed form: a hexagon 26 mm across flats is 26 / cos 30° = 30.02 mm across its
// corners, and its silhouette turns between the two, 3/π of the larger on average. IntuiCAM
// tells such a stretch from a round one; the page marks it.
#[test]
fn a_hexagon_is_marked_and_cannot_be_picked() {
    let dir = folder();
    let text = std::fs::read_to_string(dir.join(SCAN)).unwrap_or_default();
    let mut json: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}"));
    let corner = 13.0 / (std::f64::consts::PI / 6.0).cos();
    for s in json["samples"].as_array_mut().into_iter().flatten() {
        if s["z"]
            .as_f64()
            .is_some_and(|z| (-44.0..=-36.0).contains(&z))
        {
            s["r_min"] = 13.0.into();
            s["r_max"] = corner.into();
            s["r_mean"] = (corner * 3.0 / std::f64::consts::PI).into();
        }
    }
    std::fs::write(dir.join(SCAN), json.to_string()).unwrap_or_else(|e| panic!("{e}"));
    let mut h = open(&dir, 720.0);
    hold(&mut h);
    shot(&mut h, "issues/105/hexagon.png");
    let page = h.state().machine.program_page();
    let part = page.scan().unwrap_or_else(|| panic!("no scan")).part();
    assert_eq!(part.not_round.len(), 1, "{:?}", part.not_round);
    let n = part.not_round[0];
    assert!((n.d_min - 26.0).abs() < 0.01 && (n.d_max - 2.0 * corner).abs() < 0.01);
    // no surface to tap there
    let inside = |z: f64| z < n.z_front - 0.5 && z > n.z_back + 0.5;
    assert!(
        part.features
            .iter()
            .all(|f| !inside((f.z_front + f.z_back) / 2.0))
    );
}

fn cuts(h: &H) -> Vec<Cut> {
    let page = h.state().machine.program_page();
    page.scan().map(|s| s.cuts().to_vec()).unwrap_or_default()
}

/// Runs the program, pressing Continue at each stop for a tool, until `done`.
fn run_until(h: &mut H, done: impl Fn(&H, ProgramState) -> bool) {
    let t0 = std::time::Instant::now();
    loop {
        let c = h.state_mut().machine.controller_mut();
        let state = c.status().unwrap_or_else(|e| panic!("{e}")).program_state;
        h.step();
        if done(h, state) {
            break;
        }
        if state == ProgramState::Paused && h.query_by_label("Continue").is_some() {
            press(h, "Continue");
        }
        assert!(t0.elapsed().as_secs() < 60, "the program does not end");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.step();
    h.step();
}

// Reference: LinuxCNC's line at the end of a program and after an abort, observed on the
// sim (`docs/bridge/linuxcnc-observed.md`, issue #40), which tell a finished program from a
// stopped one; `program_run_live.rs` checks the finished one on LinuxCNC itself. That a cut
// part needs a new scan is closed form: material is gone that the scan still shows.
#[test]
fn a_part_that_was_cut_needs_a_new_scan() {
    let can_run = |h: &H| !h.get_by_label("Run program").accesskit_node().is_disabled();
    let dir = folder();
    let mut h = open(&dir, 720.0);
    hold(&mut h);
    tap(&mut h, "Diameter Ø20.0");
    enter(&mut h, "New diameter", "19.6");
    press(&mut h, "Change it");
    // the mock moves five times as fast; at a hundred times the whole cut takes 50 ms, and a
    // busy computer draws no frame in that time
    let c = h.state_mut().machine.controller_mut();
    c.command(&Command::SetFeedOverride(500.0))
        .unwrap_or_else(|e| panic!("{e}"));

    // stopped at the first tool: nothing was cut, and the scan still holds
    press(&mut h, "Run program");
    run_until(&mut h, |h, _| h.query_by_label("Continue").is_some());
    press(&mut h, "Stop program");
    assert!(cuts(&h).is_empty() && can_run(&h));

    press(&mut h, "Run program");
    run_until(&mut h, |_, s| s == ProgramState::Idle);
    let ends = |h: &H| cuts(h).iter().map(|c| c.end).collect::<Vec<_>>();
    assert_eq!(ends(&h), [CutEnd::Finished]);
    assert!(!can_run(&h));
    h.get_by_label("Scan the part again.");
    in_view(&h, "cut", &["Go on with the old scan", "Read 6 notes"]);
    shot(&mut h, "issues/106/cut.png");
    let first = cuts(&h);
    drop(h);

    // the same after a restart, and starting again does not make the scan any newer
    for button in ["Start again", "Go on with these"] {
        let mut h = open(&dir, 720.0);
        h.get_by_label_contains("to the end of the program.");
        in_view(&h, "saved", &["Go on with these", "Start again"]);
        if button == "Go on with these" {
            shot(&mut h, "issues/106/offered.png");
        }
        press(&mut h, button);
        if button == "Start again" {
            hold(&mut h);
        }
        assert_eq!(cuts(&h), first);
        h.get_by_label("Scan the part again.");
        assert!(!can_run(&h));
        if button == "Start again" {
            // put the change back for the next round
            press(&mut h, "Go on with the old scan");
            tap(&mut h, "Diameter Ø20.0");
            enter(&mut h, "New diameter", "19.6");
            press(&mut h, "Change it");
            continue;
        }

        // the operator may cut again, and stops it on the way
        press(&mut h, "Go on with the old scan");
        assert!(can_run(&h));
        press(&mut h, "Run program");
        run_until(&mut h, |h, _| cuts(h).len() == 2);
        assert_eq!(ends(&h), [CutEnd::Finished, CutEnd::NotSeen]);
        press(&mut h, "Stop program");
        assert_eq!(ends(&h), [CutEnd::Finished, CutEnd::Stopped]);
        h.get_by_label_contains("The program stopped before its end.");
        assert!(!can_run(&h));
    }

    // a new scan starts afresh
    let scan = std::fs::read_to_string(dir.join(SCAN)).unwrap_or_default();
    std::fs::write(dir.join(SCAN), scan + "\n").unwrap_or_else(|e| panic!("{e}"));
    let mut h = open(&dir, 720.0);
    hold(&mut h);
    assert!(cuts(&h).is_empty());
    h.get_by_label("Change a surface of the part.");
}

// Reference: IntuiCAM's CLI, byte for byte (`tests/programs/scans/SOURCE.md`): a thread with
// a fillet on the diameter behind it, made on a 1280 × 720 panel (issue #114).
#[test]
fn a_thread_and_a_fillet_are_cut() {
    let dir = folder();
    let mut h = open(&dir, 720.0);
    hold(&mut h);
    tap(&mut h, "Diameter Ø19.99");
    in_view(
        &h,
        "a step on both sides",
        &["Groove", "Edge", "Thread", "Fillet", "Shoulder"],
    );
    shot(&mut h, "issues/114/choices.png");
    enter(&mut h, "New diameter", "19");
    press(&mut h, "Change it");
    tap(&mut h, "Diameter Ø20.0");
    press(&mut h, "Thread");
    press(&mut h, "Size");
    shot(&mut h, "issues/114/sizes.png");
    press(&mut h, "M20x1.5-6g");
    enter(&mut h, "Length", "12");
    in_view(
        &h,
        "a thread",
        &["Size", "Length", "Cut this thread", "Back"],
    );
    press(&mut h, "Cut this thread");
    tap(&mut h, "Diameter Ø19.99");
    press(&mut h, "Fillet");
    enter(&mut h, "Radius", "0.4");
    press(&mut h, "Leave this fillet");
    shot(&mut h, "issues/114/changed.png");
    let want = std::fs::read_to_string(scans().join("thread_shaft.ngc.expected"))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(made(&h).as_deref(), Some(want.as_str()));
    drop(h);

    // the thread and the fillet are saved like every other change
    let mut h = open(&dir, 720.0);
    h.get_by_label("M20x1.5-6g on Ø20.012, 12 long");
    press(&mut h, "Go on with these");
    assert_eq!(made(&h).as_deref(), Some(want.as_str()));
}

/// The active work offset's `Z`, as the controller has it.
fn zero_z(h: &mut H) -> f64 {
    let s = h.state_mut().machine.controller_mut().status();
    let s = s.unwrap_or_else(|e| panic!("{e}"));
    let z = s.work_offset.iter().find(|(a, _)| *a == Axis::Z);
    z.map_or(f64::NAN, |(_, z)| *z)
}

// Reference: IntuiCAM's CLI, byte for byte (`tests/programs/scans/SOURCE.md`). Its zero is
// the new front face, so the work offset has to go by what comes off, towards the chuck:
// along -Z (ISO 841). The numbers are differences of the depths typed (issue #113).
#[test]
fn a_faced_part_moves_the_zero_once() {
    let can_run = |h: &H| !h.get_by_label("Run program").accesskit_node().is_disabled();
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} is not {b}");
    let face = |h: &mut H, depth: &str| {
        press(h, "Face the front end");
        clear(h, "Take off");
        enter(h, "Take off", depth);
        in_view(h, "the front face", &["Take off", "Face it", "Back"]);
        press(h, "Face it");
    };
    let dir = folder();
    let mut h = open(&dir, 720.0);
    let c = h.state_mut().machine.controller_mut();
    for cmd in [
        Command::SetMode(OperatingMode::ManualDataInput),
        Command::TouchOffWork {
            axis: Axis::Z,
            position: 20.0,
        },
    ] {
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
    }
    let start = zero_z(&mut h);
    hold(&mut h);
    tap(&mut h, "Diameter Ø20.0");
    enter(&mut h, "New diameter", "19.6");
    press(&mut h, "Change it");
    assert!(can_run(&h));
    press(&mut h, "Face the front end");
    shot(&mut h, "issues/113/depth.png");
    press(&mut h, "Back");
    face(&mut h, "0.5");
    let want = std::fs::read_to_string(scans().join("faced_shaft.ngc.expected"))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(made(&h).as_deref(), Some(want.as_str()));

    // nothing runs until the zero is on the new face
    assert!(!can_run(&h));
    h.get_by_label("Put the zero on the front face.");
    in_view(
        &h,
        "zero",
        &[
            "Move the zero 0.5 mm",
            "It is there already",
            "Face the front end",
        ],
    );
    shot(&mut h, "issues/113/zero.png");
    press(&mut h, "Move the zero 0.5 mm");
    near(zero_z(&mut h), start - 0.5);
    assert!(can_run(&h));
    shot(&mut h, "issues/113/ready.png");
    drop(h);

    // the move is remembered: another depth moves it by the difference only
    let mut h = open(&dir, 720.0);
    h.get_by_label("0.5 off the front face");
    press(&mut h, "Go on with these");
    // another machine zero than the one that was set: it is asked for again
    assert!(!can_run(&h));
    press(&mut h, "It is there already");
    assert!(can_run(&h));
    let start = zero_z(&mut h);
    face(&mut h, "0.8");
    press(&mut h, "Move the zero 0.3 mm");
    near(zero_z(&mut h), start - 0.3);
    assert!(can_run(&h));

    // without the facing, the zero has to go all the way back
    press(&mut h, "Undo 0.8 off the front face");
    assert!(!can_run(&h));
    shot(&mut h, "issues/113/back.png");
    press(&mut h, "Move the zero 0.8 mm");
    near(zero_z(&mut h), start + 0.5);
    assert!(can_run(&h));
}
