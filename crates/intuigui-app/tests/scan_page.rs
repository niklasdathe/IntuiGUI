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

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_controller::Controller;
use intuigui_protocol::Command;

type H = Harness<'static, IntuiGui>;

fn scans() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/scans")
}

fn page() -> H {
    let mut lathe = MockLathe::new(MockConfig::modulathe_v2());
    for c in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        lathe.command(&c).unwrap_or_else(|e| panic!("{e}"));
    }
    let mut gui = IntuiGui::new(Box::new(lathe));
    gui.machine.set_program_dir(scans());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    press(&mut h, "Program");
    press(&mut h, "collar_shaft.json");
    // the mock takes real time to home
    let t0 = std::time::Instant::now();
    while h.query_by_label("Say how the part is held.").is_none() {
        assert!(t0.elapsed().as_secs() < 10, "homing timed out");
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.step();
    }
    h
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
    h.step();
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

fn hold(h: &mut H) {
    enter(h, "Front face to jaws", "50");
    enter(h, "In the jaws", "25");
    press(h, "Held like this");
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
    let mut h = page();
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
    press(&mut h, "Add a groove");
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
